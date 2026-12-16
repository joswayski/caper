//! A person's profile card, as on the egui desktop: their avatar (a picture
//! opens the viewer), name and @username, Open conversation, a More menu
//! (Invite to space, Block or Unblock) and a composer that sends them a DM.
//! Your own card says "You". Opened from member rows, authors and mention
//! pills. A child of `app`, so it reads and changes the app's state.

use super::{App, popup};
use crate::images::{Avatar, AvatarView, Icon};
use crate::ui::label;
use caper_client::mentions::{self, Profile};
use caper_client::model::{Author, BlockedAccount, DirectConversation, Space};
use caper_client::worker::{AccountOperation, Command};
use gtk::{gdk, glib, prelude::*};
use std::collections::HashMap;
use std::rc::Rc;

/// What the open card is doing, kept in the app's state.
#[derive(Default)]
pub(super) struct CardState {
    pub person: String,
    pub author: Option<Author>,
    pub sending: bool,
    pub status: Option<String>,
    pub error: Option<String>,
    pub choosing_space: bool,
    /// The invitation on its way: its request and space.
    pub inviting: Option<(u64, String)>,
    /// Spaces already answered: "Invited" or "Member".
    pub invited: HashMap<String, &'static str>,
    /// An uncertain failed send retries with the same message id.
    pub retry_id: Option<String>,
    /// KLIPY's share for the GIF on its way, sent once it is delivered.
    pub share: Option<caper_client::klipy::Share>,
}

/// The open card's widgets.
pub(super) struct Card {
    pub popover: gtk::Popover,
    pub person: String,
    identity: gtk::Box,
    /// Built once and updated in place: replacing a widget that owns an
    /// open (or closing) popover leaves its pointer grab behind on GTK 4.8.
    more: gtk::ToggleButton,
    invite: gtk::Button,
    /// Block or Unblock, whichever applies.
    block: gtk::Button,
    unblock: gtk::Button,
    open: gtk::Button,
    close: gtk::Button,
    details: gtk::Box,
    composer: Option<(gtk::TextView, gtk::Button)>,
    /// The composer's GIF button, shown while GIFs are on.
    gif: Option<gtk::Button>,
    /// The identity row was built for this name and picture.
    built: std::cell::RefCell<Option<Profile>>,
    /// Opened as a dropdown under the DM header name (profile actions only).
    menu_only: bool,
}

impl App {
    /// Opens `id`'s card at `anchor`, replacing any other.
    pub(super) fn open_profile(
        self: &Rc<Self>,
        id: String,
        author: Option<Author>,
        anchor: &gtk::Widget,
    ) {
        self.open_profile_inner(id, author, anchor, false);
    }

    /// Opens the 1:1 DM header dropdown at `anchor` with Invite to space / Block / Unblock.
    pub(super) fn open_dm_header_menu(self: &Rc<Self>, anchor: &gtk::Widget) {
        let already = self
            .profile
            .try_borrow()
            .is_ok_and(|card| card.as_ref().is_some_and(|card| card.menu_only));
        if already {
            self.close_profile();
            return;
        }
        let peer_id = self
            .state
            .borrow()
            .open_direct_peer()
            .map(|peer| peer.id.clone());
        if let Some(id) = peer_id {
            self.open_profile_inner(id, None, anchor, true);
        }
    }

    fn open_profile_inner(
        self: &Rc<Self>,
        id: String,
        author: Option<Author>,
        anchor: &gtk::Widget,
        menu_only: bool,
    ) {
        if self
            .state
            .borrow()
            .card
            .as_ref()
            .is_some_and(|card| card.sending)
        {
            return;
        }
        self.close_profile();
        let Some(profile) = self.state.borrow().profile_of(&id, author.as_ref()) else {
            return;
        };
        let in_direct = self
            .state
            .borrow()
            .open_direct_peer()
            .is_some_and(|peer| peer.id == id);
        self.state.borrow_mut().card = Some(CardState {
            person: id.clone(),
            author,
            ..CardState::default()
        });
        let popover = gtk::Popover::new();
        popover.add_css_class("profile-card");
        let root = gtk::Box::new(gtk::Orientation::Vertical, if menu_only { 6 } else { 12 });
        root.set_size_request(if menu_only { 216 } else { 288 }, -1);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let identity = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        identity.set_hexpand(true);
        top.append(&identity);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        actions.set_valign(gtk::Align::Center);
        top.append(&actions);
        // More reveals its actions inside the card: a popover nested in
        // this one loses the pointer grab on GTK 4.8 once an item is clicked.
        let more: gtk::ToggleButton = crate::app::named("GtkToggleButton", "More profile actions");
        more.set_tooltip_text(Some("More"));
        more.set_child(Some(&self.images.icon_image(Icon::More, "#b9bcbe", 18)));
        more.add_css_class("flat");
        let items = gtk::Box::new(gtk::Orientation::Vertical, 2);
        items.add_css_class("profile-actions");
        let [invite, block, unblock] = [
            ("Invite to space", Icon::UserPlus),
            ("Block", Icon::Ban),
            ("Unblock", Icon::Ban),
        ]
        .map(|(text, icon)| {
            let item: gtk::Button = crate::app::named("GtkButton", text);
            item.set_child(Some(&crate::ui::menu_line(&self.images, icon, text)));
            item.add_css_class("flat");
            items.append(&item);
            item
        });
        if !menu_only {
            more.bind_property("active", &items, "visible")
                .sync_create()
                .build();
        }
        let (app, toggle) = (self.clone(), more.clone());
        invite.connect_clicked(move |_| {
            if !menu_only {
                toggle.set_active(false);
            }
            if let Some(card) = app.state.borrow_mut().card.as_mut() {
                card.choosing_space = !card.choosing_space;
            }
            app.render_profile();
        });
        for button in [&block, &unblock] {
            let (app, toggle) = (self.clone(), more.clone());
            button.connect_clicked(move |_| {
                if !menu_only {
                    toggle.set_active(false);
                }
                let app = app.clone();
                glib::idle_add_local_once(move || app.profile_block());
            });
        }
        let open: gtk::Button = crate::app::named("GtkButton", "Open conversation");
        open.set_child(Some(&self.images.icon_image(
            Icon::MessageCircle,
            "#b9bcbe",
            18,
        )));
        open.set_tooltip_text(Some("Open conversation"));
        open.add_css_class("flat");
        let app = self.clone();
        open.connect_clicked(move |_| app.profile_send(true));
        let close: gtk::Button = crate::app::named("GtkButton", "Close profile");
        close.set_tooltip_text(Some("Close"));
        close.set_child(Some(&self.images.icon_image(Icon::Close, "#b9bcbe", 18)));
        close.add_css_class("flat");
        let app = self.clone();
        close.connect_clicked(move |_| {
            app.close_profile();
            app.focus_composer();
        });
        for button in [
            more.upcast_ref::<gtk::Widget>(),
            open.upcast_ref(),
            close.upcast_ref(),
        ] {
            actions.append(button);
        }
        if !menu_only {
            root.append(&top);
        }
        root.append(&items);
        let details = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.append(&details);
        // Built for anyone you could message (except when already in a 1:1 DM with them); hidden while they're blocked.
        let composer = (!menu_only && !in_direct && !profile.me && profile.username.is_some())
            .then(|| {
                // The box, with the selection's formatting toolbar above its line.
                let shell = gtk::Box::new(gtk::Orientation::Vertical, 8);
                shell.add_css_class("composer");
                shell.add_css_class("profile-composer");
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                shell.append(&line);
                // Named by its placeholder, as web's field.
                let view: gtk::TextView = crate::app::named(
                    "GtkTextView",
                    &format!(
                        "Message @{}",
                        profile.username.as_deref().unwrap_or_default()
                    ),
                );
                view.set_wrap_mode(gtk::WrapMode::WordChar);
                view.set_accepts_tab(false);
                view.set_hexpand(true);
                let rich = crate::composing::attach(&view, &shell);
                let placeholder = label(
                    &format!(
                        "Message @{}",
                        profile.username.as_deref().unwrap_or_default()
                    ),
                    &["placeholder"],
                );
                placeholder.set_can_target(false);
                placeholder.set_valign(gtk::Align::Start);
                placeholder.set_ellipsize(gtk::pango::EllipsizeMode::End);
                let overlay = gtk::Overlay::new();
                overlay.set_child(Some(
                    &gtk::ScrolledWindow::builder()
                        .hscrollbar_policy(gtk::PolicyType::Never)
                        .propagate_natural_height(true)
                        .max_content_height(120)
                        .child(&view)
                        .hexpand(true)
                        .build(),
                ));
                overlay.add_overlay(&placeholder);
                overlay.set_hexpand(true);
                line.append(&overlay);
                let empty = placeholder.clone();
                view.buffer()
                    .connect_changed(move |buffer| empty.set_visible(buffer.char_count() == 0));
                // The channel composer's GIF button: a chosen GIF goes alone.
                let gif: gtk::Button = crate::app::named("GtkButton", "Send a GIF");
                gif.set_child(Some(&self.images.icon_image(Icon::Gif, "#b9bcbe", 18)));
                gif.set_tooltip_text(Some("Send a GIF"));
                gif.set_valign(gtk::Align::End);
                gif.add_css_class("flat");
                gif.add_css_class("composer-tool");
                gif.set_visible(false);
                let app = self.clone();
                gif.connect_clicked(move |button| app.toggle_profile_gifs(button.upcast_ref()));
                self.warm_gifs_on_hover(&gif);
                line.append(&gif);
                let send: gtk::Button = crate::app::named("GtkButton", "Send message");
                send.set_tooltip_text(Some("Send message"));
                send.set_child(Some(&self.images.icon_image(Icon::Send, "#b9bcbe", 18)));
                send.set_valign(gtk::Align::End);
                send.add_css_class("flat");
                send.add_css_class("send");
                // Hidden while there is nothing to send (render_profile); it
                // fades in, and a click leaves the caret in the field.
                send.set_visible(false);
                send.set_focus_on_click(false);
                crate::ui::arrive(&send);
                line.append(&send);
                let (shown, app) = (send.clone(), Rc::downgrade(self));
                view.buffer().connect_changed(move |buffer| {
                    let retry = app.upgrade().is_some_and(|app| {
                        app.state.try_borrow().is_ok_and(|state| {
                            state
                                .card
                                .as_ref()
                                .is_some_and(|card| card.retry_id.is_some())
                        })
                    });
                    shown.set_visible(crate::ui::has_text(buffer) || retry);
                });
                root.append(&shell);
                let keys = gtk::EventControllerKey::new();
                keys.set_propagation_phase(gtk::PropagationPhase::Capture);
                let app = self.clone();
                keys.connect_key_pressed(move |_, key, _, modifiers| {
                    if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                        && !modifiers.contains(gdk::ModifierType::SHIFT_MASK)
                        && !rich.composing()
                    {
                        app.profile_send(false);
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                });
                view.add_controller(keys);
                let app = self.clone();
                send.connect_clicked(move |_| app.profile_send(false));
                (view, send, gif)
            });
        let (composer, gif) = composer.map_or((None, None), |(view, send, gif)| {
            (Some((view, send)), Some(gif))
        });
        popover.set_child(Some(&root));
        let app = Rc::downgrade(self);
        let person = id.clone();
        popover.connect_closed(move |_| {
            let Some(app) = app.upgrade() else {
                return;
            };
            // A send keeps its state so the answer still lands.
            let ours = app
                .profile
                .try_borrow()
                .is_ok_and(|card| card.as_ref().is_some_and(|card| card.person == person));
            if ours {
                let app = app.clone();
                glib::idle_add_local_once(move || {
                    app.profile.borrow_mut().take();
                    let mut state = app.state.borrow_mut();
                    if state.card.as_ref().is_some_and(|card| !card.sending) {
                        state.card = None;
                    }
                });
            }
        });
        *self.profile.borrow_mut() = Some(Card {
            popover: popover.clone(),
            person: id,
            identity,
            more,
            invite,
            block,
            unblock,
            open,
            close,
            details,
            composer: composer.clone(),
            gif,
            built: std::cell::RefCell::default(),
            menu_only,
        });
        self.render_profile();
        popup(&popover, anchor);
        if let Some((view, _)) = composer
            && self
                .profile
                .try_borrow()
                .ok()
                .and_then(|card| card.as_ref().map(|card| card.person.clone()))
                .is_some_and(|person| !self.state.borrow().blocked(&person))
        {
            view.grab_focus();
        }
    }

    pub(super) fn close_profile(&self) {
        let card = self.profile.borrow_mut().take();
        if let Some(card) = card {
            card.popover.popdown();
        }
        let mut state = self.state.borrow_mut();
        if state.card.as_ref().is_some_and(|card| !card.sending) {
            state.card = None;
        }
    }

    /// Redraws the open card from the state.
    pub(super) fn render_profile(self: &Rc<Self>) {
        let Ok(card) = self.profile.try_borrow() else {
            return;
        };
        let Some(card) = card.as_ref() else {
            return;
        };
        let state = self.state.borrow();
        let Some(open) = state
            .card
            .as_ref()
            .filter(|open| open.person == card.person)
        else {
            return;
        };
        let Some(profile) = state.profile_of(&open.person, open.author.as_ref()) else {
            return;
        };
        let person = open.person.clone();
        let blocked = state.blocked(&person);
        let protected =
            open.author.as_ref().is_some_and(|author| author.admin) || state.protected(&person);
        let spaces = state.invitable_spaces(&person);
        let can_reach = state.can_reach(&person, &profile);
        let can_message = state.can_message(&person, &profile) && !card.menu_only;
        let can_invite = can_reach && !spaces.is_empty();
        let can_block = !profile.me && state.account.is_some() && (blocked || !protected);
        let can_more = can_invite || can_block;
        let busy = open.sending || open.inviting.is_some() || state.block_busy;

        let name = profile.title();
        while let Some(child) = card.details.first_child() {
            card.details.remove(&child);
        }
        if !card.menu_only && card.built.borrow().as_ref() != Some(&profile) {
            *card.built.borrow_mut() = Some(profile.clone());
            while let Some(child) = card.identity.first_child() {
                card.identity.remove(&child);
            }
            self.profile_identity(&card.identity, &profile, &name);
        }
        card.more.set_visible(!card.menu_only && can_more);
        card.more.set_sensitive(!busy);
        card.invite.set_visible(can_invite);
        card.invite.set_sensitive(!busy);
        card.block.set_visible(can_block && !blocked && !protected);
        card.block.set_sensitive(!busy);
        card.unblock.set_visible(can_block && blocked);
        card.unblock.set_sensitive(!busy);
        card.open.set_visible(can_message);
        card.open.set_sensitive(!busy && state.token.is_some());
        card.close.set_sensitive(!busy);
        if profile.me && !card.menu_only {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let you = label("You", &["muted", "small"]);
            you.set_hexpand(true);
            you.set_xalign(0.0);
            you.set_valign(gtk::Align::Center);
            row.append(&you);
            // As on the desktop, your own card edits your profile.
            if state.account.is_some() {
                let edit = gtk::Button::with_label("Edit profile");
                edit.set_valign(gtk::Align::Center);
                let weak = Rc::downgrade(self);
                edit.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.open_profile_editor();
                    }
                });
                row.append(&edit);
            }
            card.details.append(&row);
        }
        if can_invite && open.choosing_space {
            for space in &spaces {
                let text = if open
                    .inviting
                    .as_ref()
                    .is_some_and(|(_, id)| id == &space.id)
                {
                    "Sending…".to_owned()
                } else if let Some(already) = open.invited.get(&space.id) {
                    format!("{} · {already}", space.name)
                } else {
                    space.name.clone()
                };
                let button = gtk::Button::with_label(&text);
                button.set_sensitive(!busy && !open.invited.contains_key(&space.id));
                let (app, space, username) = (
                    self.clone(),
                    space.clone(),
                    profile.username.clone().unwrap_or_default(),
                );
                let user = person.clone();
                button
                    .connect_clicked(move |_| app.invite_to_space(space.clone(), &username, &user));
                card.details.append(&button);
            }
        }
        if !profile.me
            && !card.menu_only
            && let Some(member) = state
                .detail
                .as_ref()
                .and_then(|d| d.members.iter().find(|m| m.id == person))
            && let Some(roles_button) = self.member_roles_button(&state, member)
        {
            card.details.append(&roles_button);
        }
        if let Some(status) = &open.status {
            let status = label(status, &["muted", "small"]);
            status.set_wrap(true);
            card.details.append(&status);
        }
        if let Some(error) = &open.error {
            let error = label(error, &["error", "small"]);
            error.set_wrap(true);
            card.details.append(&error);
        }
        card.details
            .set_visible(card.details.first_child().is_some());
        if let Some((view, send)) = &card.composer {
            view.set_editable(!open.sending);
            send.set_sensitive(!busy);
            send.set_visible(crate::ui::has_text(&view.buffer()) || open.retry_id.is_some());
            if let Some(line) = send.parent() {
                if let Some(shell) = line.parent() {
                    shell.set_visible(can_message);
                } else {
                    line.set_visible(can_message);
                }
            }
        }
        if let Some(gif) = &card.gif {
            gif.set_visible(state.klipy.is_some());
            gif.set_sensitive(!busy && open.retry_id.is_none() && state.token.is_some());
        }
    }

    /// The card's avatar (a picture opens the viewer), name and @username.
    fn profile_identity(self: &Rc<Self>, identity: &gtk::Box, profile: &Profile, name: &str) {
        let avatar = AvatarView::new(48, false);
        avatar.set(
            &self.images,
            &Avatar::new(
                profile
                    .display_name
                    .as_deref()
                    .or(profile.username.as_deref())
                    .unwrap_or("Profile"),
                profile.avatar_id,
                &profile.avatar_asset,
                &profile.avatar_url,
            ),
        );
        if let Some(picture) = profile
            .picture()
            .and_then(|source| caper_client::attachments::profile_picture(source, name))
        {
            // A right click offers the image menu, as on history pictures.
            let menu = gtk::GestureClick::new();
            menu.set_button(gtk::gdk::BUTTON_SECONDARY);
            let (app, image, anchor) = (self.clone(), picture.clone(), avatar.root.clone());
            menu.connect_pressed(move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                app.image_menu(image.clone(), anchor.upcast_ref());
            });
            avatar.root.add_controller(menu);
            let click = gtk::GestureClick::new();
            let app = self.clone();
            click.connect_released(move |_, _, _, _| {
                crate::viewer::open(&app.ui.window, &app.images, vec![picture.clone()], 0, None);
            });
            avatar.root.add_controller(click);
            avatar.root.set_cursor_from_name(Some("pointer"));
            avatar.root.set_tooltip_text(Some("Open profile picture"));
        }
        identity.append(&avatar.root);
        let names = gtk::Box::new(gtk::Orientation::Vertical, 2);
        names.set_valign(gtk::Align::Center);
        let title = label(name, &["profile-name"]);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        names.append(&title);
        if profile.display_name.is_some()
            && let Some(username) = &profile.username
        {
            let handle = label(&format!("@{username}"), &["muted", "small"]);
            handle.set_ellipsize(gtk::pango::EllipsizeMode::End);
            names.append(&handle);
        }
        identity.append(&names);
    }

    /// The card's Block (asks first) or Unblock.
    fn profile_block(self: &Rc<Self>) {
        let account = {
            let state = self.state.borrow();
            let Some(open) = state.card.as_ref() else {
                return;
            };
            let Some(profile) = state.profile_of(&open.person, open.author.as_ref()) else {
                return;
            };
            (
                state.blocked(&open.person),
                BlockedAccount {
                    id: open.person.clone(),
                    username: profile.username.clone().unwrap_or_default(),
                    display_name: profile.title(),
                    avatar_id: profile.avatar_id,
                    avatar_asset: profile.avatar_asset.clone(),
                    avatar_url: profile.avatar_url.clone(),
                },
            )
        };
        match account {
            (true, account) => self.set_block(account, false, None),
            (false, account) => {
                self.close_profile();
                self.confirm_block(account, None);
            }
        }
    }

    /// Sends the card's draft to the person's DM (`open_only`: only opens
    /// it), creating the conversation when needed.
    fn profile_send(self: &Rc<Self>, open_only: bool) {
        self.profile_deliver(open_only, None);
    }

    /// Sends `gif` on its own from the card to the person's DM.
    pub(super) fn profile_send_gif(
        self: &Rc<Self>,
        gif: caper_client::klipy::Gif,
        share: caper_client::klipy::Share,
    ) {
        self.profile_deliver(false, Some((gif, share)));
    }

    fn profile_deliver(
        self: &Rc<Self>,
        open_only: bool,
        gif: Option<(caper_client::klipy::Gif, caper_client::klipy::Share)>,
    ) {
        let text = self
            .profile
            .borrow()
            .as_ref()
            .and_then(|card| card.composer.as_ref())
            .map(|(view, _)| {
                let buffer = view.buffer();
                buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), true)
                    .to_string()
            })
            .unwrap_or_default();
        let mut state = self.state.borrow_mut();
        let Some(token) = state.token.clone() else {
            return;
        };
        let name = state.name();
        let uploads = state.uploads.clone();
        let epoch = state.epoch;
        let Some(open) = state.card.as_ref() else {
            return;
        };
        if open.sending || open.inviting.is_some() {
            return;
        }
        let Some(profile) = state.profile_of(&open.person, open.author.as_ref()) else {
            return;
        };
        let (person, retry) = (open.person.clone(), open.retry_id.clone());
        if !state.can_message(&person, &profile) {
            return;
        }
        let Some(username) = profile.username else {
            return;
        };
        // A GIF waits for an uncertain send to be retried first.
        if gif.is_some() && retry.is_some() {
            return;
        }
        let (gif, share) = gif.map_or((None, None), |(gif, share)| (Some(gif), Some(share)));
        let text = if gif.is_some() { String::new() } else { text };
        if !open_only && gif.is_none() && text.trim().is_empty() {
            return;
        }
        if text.chars().count() > 4_000 {
            if let Some(card) = state.card.as_mut() {
                card.error = Some("Messages can be at most 4,000 characters.".into());
            }
            drop(state);
            self.render_profile();
            return;
        }
        let card = state.card.as_mut().expect("checked above");
        card.sending = true;
        card.error = None;
        card.share = share;
        // Opening shows only as its disabled button, as on web: a line here
        // would grow the card just before it closes.
        card.status = (!open_only).then(|| "Sending…".into());
        let client_id = retry.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.worker.send(Command::SendProfile {
            epoch,
            person: person.clone(),
            token,
            send: Box::new(caper_client::profile_dm::Send {
                person,
                username,
                name,
                client_id,
                text: if open_only { String::new() } else { text },
                files: Vec::new(),
                settings: uploads,
                cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                retrying: false,
                open_only,
                voice_only: false,
                gif,
                direct: None,
            }),
        });
        drop(state);
        self.render_profile();
    }

    fn invite_to_space(self: &Rc<Self>, space: Space, username: &str, user: &str) {
        {
            let mut state = self.state.borrow_mut();
            state.membership_request += 1;
            let request = state.membership_request;
            if let Some(card) = state.card.as_mut() {
                card.inviting = Some((request, space.id.clone()));
                card.error = None;
                card.status = None;
            }
            self.account_op(
                &state,
                AccountOperation::InviteToSpace {
                    space,
                    username: username.to_owned(),
                    user: user.to_owned(),
                    request,
                },
            );
        }
        self.render_profile();
    }

    /// Block asks first; it hides their messages and stops their DMs.
    /// `request` is their message request, declined with the block.
    pub(super) fn confirm_block(self: &Rc<Self>, account: BlockedAccount, request: Option<String>) {
        if self.state.borrow().protected(&account.id) {
            return;
        }
        #[allow(deprecated)]
        let dialog = gtk::MessageDialog::builder()
            .transient_for(&self.ui.window)
            .modal(true)
            .message_type(gtk::MessageType::Question)
            .text(format!("Block {}?", account.display_name))
            .secondary_text(
                "You won't see their messages unless you choose to, and they can't send you DMs or requests.",
            )
            .build();
        dialog.add_css_class("caper");
        #[allow(deprecated)]
        {
            dialog.add_button("Cancel", gtk::ResponseType::Cancel);
            dialog.add_button("Block", gtk::ResponseType::Accept);
            if let Some(button) = dialog.widget_for_response(gtk::ResponseType::Accept) {
                button.add_css_class("destructive-action");
            }
        }
        let app = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                app.set_block(account.clone(), true, request.clone());
            }
            dialog.close();
        });
        dialog.present();
        // As web: Cancel starts focused, with its ring, so Enter never blocks.
        dialog.set_focus_visible(true);
        #[allow(deprecated)]
        if let Some(cancel) = dialog.widget_for_response(gtk::ResponseType::Cancel) {
            cancel.grab_focus();
        }
    }

    pub(super) fn set_block(
        self: &Rc<Self>,
        account: BlockedAccount,
        blocked: bool,
        request: Option<String>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.block_busy = true;
            if let Some(card) = state.card.as_mut() {
                card.error = None;
            }
            self.account_op(
                &state,
                AccountOperation::SetBlock {
                    account,
                    blocked,
                    request,
                },
            );
        }
        self.render_profile();
        self.render();
    }
}

impl super::State {
    /// The card for `id` from what is loaded: an author's own identity when
    /// nothing else knows them.
    pub(super) fn profile_of(&self, id: &str, author: Option<&Author>) -> Option<Profile> {
        let me = self.account.as_ref().map(|account| account.id.as_str());
        let listed = self
            .detail
            .as_ref()
            .map_or(&[][..], |detail| detail.members.as_slice());
        // A large space's later pages and search results know people too.
        let paged: Vec<caper_client::model::Member>;
        let members = match &self.member_pages {
            Some(pages) => {
                paged = listed.iter().chain(pages.known()).cloned().collect();
                &paged[..]
            }
            None => listed,
        };
        let people = self.people.as_deref().unwrap_or_default();
        let mut profile = match author {
            Some(author) => Some(mentions::author_profile(
                author,
                me,
                members,
                people,
                &self.directs,
            )),
            None => mentions::profile(
                &caper_client::model::Mention {
                    kind: "user".into(),
                    id: Some(id.to_owned()),
                    username: None,
                    color: None,
                },
                me,
                members,
                people,
                &self.directs,
            ),
        }?;
        if profile.me
            && let Some(account) = &self.account
        {
            profile.username.clone_from(&account.username);
            profile.display_name.clone_from(&account.display_name);
        }
        Some(profile)
    }

    /// Everyone you blocked, for collapsing their messages.
    pub(super) fn blocked_ids(&self) -> std::collections::BTreeSet<String> {
        self.blocks
            .iter()
            .flatten()
            .map(|blocked| blocked.id.clone())
            .chain(
                self.directs
                    .iter()
                    .filter(|direct| direct.blocked)
                    .filter_map(|direct| direct.peer_id().map(str::to_owned)),
            )
            .collect()
    }

    pub(super) fn blocked(&self, id: &str) -> bool {
        self.blocks
            .as_ref()
            .is_some_and(|blocks| blocks.iter().any(|blocked| blocked.id == id))
            || self
                .directs
                .iter()
                .any(|direct| direct.is_with(id) && direct.blocked)
    }

    /// Caper team accounts can't be blocked.
    /// A message author you may block or unblock from its menu: not you,
    /// a guest, or (unless already blocked) Caper staff.
    pub(super) fn blockable_author(
        &self,
        author: &caper_client::model::Author,
    ) -> Option<BlockedAccount> {
        let me = self.account.as_ref().map(|account| account.id.as_str());
        if author.is_guest
            || Some(author.id.as_str()) == me
            || (!self.blocked(&author.id) && (author.admin || self.protected(&author.id)))
        {
            return None;
        }
        let username = self
            .detail
            .iter()
            .flat_map(|detail| &detail.members)
            .find(|member| member.id == author.id)
            .map(|member| member.username.clone())
            .or_else(|| {
                self.directs
                    .iter()
                    .flat_map(DirectConversation::people)
                    .find(|peer| peer.id == author.id)
                    .map(|peer| peer.username.clone())
            })
            .unwrap_or_default();
        Some(BlockedAccount {
            id: author.id.clone(),
            username,
            display_name: author.name.clone(),
            avatar_id: author.avatar_id,
            avatar_asset: author.avatar_asset.clone(),
            avatar_url: author.avatar_url.clone(),
        })
    }

    pub(super) fn protected(&self, id: &str) -> bool {
        self.directs
            .iter()
            .flat_map(DirectConversation::people)
            .any(|peer| peer.id == id && (peer.admin || peer.team))
            || self
                .people
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|person| person.id == id && person.admin)
            || self
                .detail
                .iter()
                .flat_map(|detail| &detail.members)
                .any(|member| member.id == id && member.admin)
    }

    /// The other person in the open 1:1 DM (not personal notes, a group DM, or a feedback visit).
    pub(super) fn open_direct_peer(&self) -> Option<&caper_client::model::DirectPeer> {
        if self.visiting().is_some() {
            return None;
        }
        let id = self.direct.as_ref()?;
        let me = self.account.as_ref().map(|account| account.id.as_str());
        self.directs
            .iter()
            .find(|direct| &direct.id == id && !direct.is_group())
            .and_then(|direct| direct.peer.as_ref())
            .filter(|peer| Some(peer.id.as_str()) != me)
    }

    pub(super) fn dm_header_has_menu(&self) -> bool {
        let Some(peer) = self.open_direct_peer() else {
            return false;
        };
        let blocked = self.blocked(&peer.id);
        let protected = self.protected(&peer.id);
        let can_invite = !blocked && !self.invitable_spaces(&peer.id).is_empty();
        let can_block = self.account.is_some() && (blocked || !protected);
        can_invite || can_block
    }

    fn can_reach(&self, id: &str, profile: &Profile) -> bool {
        !profile.me && !self.blocked(id) && profile.username.is_some()
    }

    fn can_message(&self, id: &str, profile: &Profile) -> bool {
        self.can_reach(id, profile) && self.open_direct_peer().is_none_or(|peer| peer.id != id)
    }

    /// Spaces where you can invite (Create invites) that `id` is not in
    /// (the open one only if they aren't).
    fn invitable_spaces(&self, id: &str) -> Vec<Space> {
        let member_of_open = self
            .detail
            .as_ref()
            .filter(|detail| {
                detail
                    .members
                    .iter()
                    .chain(self.member_pages.iter().flat_map(|pages| pages.known()))
                    .any(|member| member.id == id)
            })
            .map(|detail| detail.space.id.as_str());
        self.spaces
            .iter()
            .filter(|space| {
                let me = self.account.as_ref().map(|account| account.id.as_str());
                // The open space's bits are fresher than the list's.
                let invites = match self.detail.as_ref() {
                    Some(detail) if detail.space.id == space.id => {
                        detail.can(me, caper_client::permissions::CREATE_INVITES)
                    }
                    _ => space.can(me, caper_client::permissions::CREATE_INVITES),
                };
                me.is_some() && invites && member_of_open != Some(space.id.as_str())
            })
            .cloned()
            .collect()
    }
}
