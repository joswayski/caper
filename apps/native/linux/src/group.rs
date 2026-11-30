//! Group DMs, as on web: Group settings (the name, the members with Add
//! and, for the owner, Remove, and Leave group) from the conversation
//! header, and the "Leave <title>?" confirmation from there or a group
//! row's menu. A child of `app`.

use super::admin::{actions, button, heading, hint};
use super::{App, State};
use crate::images::{Avatar, AvatarView};
use crate::ui::label;
use caper_client::mentions;
use caper_client::model::{
    DirectConversation, GROUP_ADD_NOTE, GROUP_FULL_PLACEHOLDER, GROUP_NAME_NOTE, LEAVE_GROUP_NOTE,
};
use caper_client::worker::{AccountOperation, AccountResult, GroupChange};
use gtk::{gio, glib, prelude::*};
use std::rc::Rc;

/// What Group settings and Leave group show besides the group itself.
#[derive(Default)]
pub(super) struct GroupState {
    /// The change in flight: `name`, `add`, `leave` or a removed member's ID.
    busy: Option<String>,
    error: Option<String>,
    /// An add went through: the username field empties.
    added: bool,
}

/// Group settings' widgets.
pub(super) struct SettingsWindow {
    id: String,
    window: gtk::Window,
    name: gtk::Entry,
    save: gtk::Button,
    count: gtk::Label,
    field: Rc<crate::people::PeopleField>,
    add: gtk::Button,
    members: gtk::Box,
    error: gtk::Label,
    leave: gtk::Button,
    /// What `members` was last built from, so a render keeps its buttons.
    shown: String,
}

/// The "Leave <title>?" confirmation's widgets.
pub(super) struct LeaveWindow {
    id: String,
    window: gtk::Window,
    error: gtk::Label,
    cancel: gtk::Button,
    leave: gtk::Button,
}

#[derive(Default)]
pub(super) struct Dialogs {
    settings: Option<SettingsWindow>,
    leave: Option<LeaveWindow>,
}

impl State {
    /// The group with this ID, when it is still in your list.
    fn group(&self, id: &str) -> Option<&DirectConversation> {
        self.directs
            .iter()
            .find(|direct| direct.id == id && direct.is_group())
    }
}

impl App {
    /// The header's Group settings and the `group.settings` and
    /// `group.leave` menu actions (their target is the group's ID).
    pub(super) fn connect_groups(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.ui.group_settings.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                let id = app.state.borrow().direct.clone();
                if let Some(id) = id {
                    app.open_group_settings(id);
                }
            }
        });
        let group = gio::SimpleActionGroup::new();
        for name in ["settings", "leave"] {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, parameter| {
                if let (Some(app), Some(id)) = (
                    weak.upgrade(),
                    parameter.and_then(|value| value.get::<String>()),
                ) {
                    if name == "settings" {
                        app.open_group_settings(id);
                    } else {
                        app.open_leave_group(id);
                    }
                }
            });
            group.add_action(&action);
        }
        self.ui.window.insert_action_group("group", Some(&group));
    }

    /// A group row's menu items after its notification ones, as on web.
    pub(super) fn group_menu(
        state: &State,
        scope: &caper_client::notifications::Scope,
    ) -> Option<gio::Menu> {
        let caper_client::notifications::Scope::Direct(id) = scope else {
            return None;
        };
        state.group(id)?;
        let menu = gio::Menu::new();
        let item = |text: &str, action: &str, icon: crate::images::Icon| {
            let item = gio::MenuItem::new(Some(text), None);
            item.set_action_and_target_value(Some(action), Some(&id.to_variant()));
            crate::images::set_menu_icon(&item, icon);
            item
        };
        menu.append_item(&item(
            "Group settings",
            "group.settings",
            crate::images::Icon::Settings,
        ));
        menu.append_item(&item(
            "Leave group",
            "group.leave",
            crate::images::Icon::LogOut,
        ));
        Some(menu)
    }

    fn close_group_dialogs(&self) {
        let dialogs = std::mem::take(&mut *self.group_dialog.borrow_mut());
        if let Some(settings) = dialogs.settings {
            settings.window.destroy();
        }
        if let Some(leave) = dialogs.leave {
            leave.window.destroy();
        }
    }

    pub(super) fn open_group_settings(self: &Rc<Self>, id: String) {
        self.close_group_dialogs();
        let (title, name) = {
            let mut state = self.state.borrow_mut();
            let Some(group) = state.group(&id).and_then(|direct| direct.group.clone()) else {
                return;
            };
            state.group = GroupState::default();
            self.load_people(&state);
            (group.title, group.name.unwrap_or_default())
        };
        let (window, root, _) = self.admin_shell("Group settings", 440);
        root.append(&heading("Group name"));
        let entry: gtk::Entry = crate::app::named("GtkEntry", "Group name");
        entry.set_text(&name);
        entry.set_max_length(80);
        entry.set_placeholder_text(Some(&title));
        root.append(&entry);
        root.append(&hint(GROUP_NAME_NOTE));
        let save = button("Save name", "primary");
        save.set_halign(gtk::Align::End);
        root.append(&save);

        let members_heading = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let members_title = heading("Members");
        members_title.set_hexpand(true);
        members_heading.append(&members_title);
        let count = label("", &["muted", "small"]);
        members_heading.append(&count);
        root.append(&members_heading);
        let add_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let field = crate::people::PeopleField::new(self.images.clone(), "Add by username");
        field.root.set_hexpand(true);
        add_line.append(&field.root);
        let add = button("Add", "");
        add.set_valign(gtk::Align::Start);
        add_line.append(&add);
        root.append(&add_line);
        root.append(&hint(GROUP_ADD_NOTE));
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_visible(false);
        root.append(&error);
        let members = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.append(&members);
        let leave = button("Leave group", "destructive-action");
        leave.set_halign(gtk::Align::Start);
        leave.set_margin_top(8);
        root.append(&leave);
        window.set_child(Some(&root));

        let weak = Rc::downgrade(self);
        entry.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.render_group();
            }
        });
        let weak = Rc::downgrade(self);
        save.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.save_group_name();
            }
        });
        let weak = Rc::downgrade(self);
        entry.connect_activate(move |_| {
            if let Some(app) = weak.upgrade() {
                app.save_group_name();
            }
        });
        let weak = Rc::downgrade(self);
        field.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.state.borrow_mut().group.error = None;
                app.render_group();
            }
        });
        let weak = Rc::downgrade(self);
        add.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.add_group_member();
            }
        });
        let weak = Rc::downgrade(self);
        field.entry.connect_activate(move |_| {
            if let Some(app) = weak.upgrade() {
                app.add_group_member();
            }
        });
        let (weak, target) = (Rc::downgrade(self), id.clone());
        leave.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                let target = target.clone();
                // Not while this window's own click is being handled.
                glib::idle_add_local_once(move || app.open_leave_group(target));
            }
        });
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.group_dialog.borrow_mut().settings.take();
            }
            glib::Propagation::Proceed
        });
        self.group_dialog.borrow_mut().settings = Some(SettingsWindow {
            id,
            window: window.clone(),
            name: entry.clone(),
            save,
            count,
            field,
            add,
            members,
            error,
            leave,
            shown: String::new(),
        });
        self.render_group();
        window.present();
        entry.grab_focus();
    }

    pub(super) fn open_leave_group(self: &Rc<Self>, id: String) {
        self.close_group_dialogs();
        let title = {
            let mut state = self.state.borrow_mut();
            let Some(direct) = state.group(&id) else {
                return;
            };
            let title = direct.title().to_owned();
            state.group = GroupState::default();
            title
        };
        let (window, root, _) = self.admin_shell(&format!("Leave {title}?"), 440);
        let note = label(LEAVE_GROUP_NOTE, &[]);
        note.set_wrap(true);
        note.set_max_width_chars(48);
        root.append(&note);
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_visible(false);
        root.append(&error);
        let cancel = button("Cancel", "");
        let leave = button("Leave group", "destructive-action");
        root.append(&actions(&cancel, &leave));
        window.set_child(Some(&root));
        let weak = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        let (weak, target) = (Rc::downgrade(self), id.clone());
        leave.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                let me = app
                    .state
                    .borrow()
                    .account
                    .as_ref()
                    .map(|account| account.id.clone());
                if let Some(me) = me {
                    app.change_group(&target, "leave", GroupChange::Remove(me));
                }
            }
        });
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.group_dialog.borrow_mut().leave.take();
            }
            glib::Propagation::Proceed
        });
        self.group_dialog.borrow_mut().leave = Some(LeaveWindow {
            id,
            window: window.clone(),
            error,
            cancel,
            leave: leave.clone(),
        });
        self.render_group();
        window.present();
        leave.grab_focus();
    }

    /// Sends one change; its button says so until the answer.
    fn change_group(self: &Rc<Self>, id: &str, busy: &str, change: GroupChange) {
        {
            let mut state = self.state.borrow_mut();
            if state.group.busy.is_some() {
                return;
            }
            state.group.busy = Some(busy.to_owned());
            state.group.error = None;
            self.account_op(
                &state,
                AccountOperation::Group {
                    id: id.to_owned(),
                    change,
                },
            );
        }
        self.render_group();
    }

    fn save_group_name(self: &Rc<Self>) {
        let Some((id, name)) = self
            .group_dialog
            .borrow()
            .settings
            .as_ref()
            .map(|settings| (settings.id.clone(), settings.name.text().trim().to_owned()))
        else {
            return;
        };
        let saved = self
            .state
            .borrow()
            .group(&id)
            .and_then(|direct| direct.group.as_ref())
            .map(|group| group.name.clone().unwrap_or_default());
        if saved.is_none_or(|saved| saved == name) {
            return;
        }
        let name = (!name.is_empty()).then_some(name);
        self.change_group(&id, "name", GroupChange::Rename(name));
    }

    fn add_group_member(self: &Rc<Self>) {
        let Some((id, username)) = self
            .group_dialog
            .borrow()
            .settings
            .as_ref()
            .map(|settings| (settings.id.clone(), settings.field.text()))
        else {
            return;
        };
        if username.is_empty() {
            return;
        }
        if username.len() < 3 {
            self.state.borrow_mut().group.error = Some("Enter an exact username.".into());
            self.render_group();
            return;
        }
        self.change_group(&id, "add", GroupChange::Add(vec![username]));
    }

    /// A finished rename, add or removal (yourself: you left).
    pub(super) fn group_result(&self, state: &mut State, result: AccountResult) {
        let AccountResult::Group { id, change, result } = result else {
            return;
        };
        state.group.busy = None;
        state.layout += 1;
        let me = state.account.as_ref().map(|account| account.id.clone());
        match (result, change) {
            (Err(error), _) => state.group.error = Some(error),
            (Ok(Some(updated)), change) => {
                state.group.error = None;
                state.group.added = matches!(change, GroupChange::Add(_));
                if state.direct.as_deref() == Some(&id) {
                    state.channel_name = updated.title().to_owned();
                }
                match state.directs.iter_mut().find(|direct| direct.id == id) {
                    Some(direct) => *direct = updated,
                    None => state.directs.push(updated),
                }
            }
            (Ok(None), GroupChange::Remove(member)) if Some(&member) == me.as_ref() => {
                state.group.error = None;
                state.directs.retain(|direct| direct.id != id);
                state.drafts.set(&id, "");
                if state.direct.as_deref() == Some(&id) {
                    if let Some(space) = state.spaces.first().map(|space| space.id.clone()) {
                        self.navigate(state, Some(space), None);
                    } else {
                        self.leave_conversation(state);
                        state.channel = None;
                        state.direct = None;
                    }
                }
            }
            (Ok(None), GroupChange::Remove(member)) => {
                state.group.error = None;
                if let Some(direct) = state.directs.iter_mut().find(|direct| direct.id == id) {
                    direct.without_member(&member);
                }
            }
            (Ok(None), _) => {}
        }
    }

    /// Group settings and Leave group from the current state; either
    /// closes when its group has left the list.
    pub(super) fn render_group(self: &Rc<Self>) {
        let gone = {
            let dialogs = self.group_dialog.borrow();
            let state = self.state.borrow();
            let settings = dialogs
                .settings
                .as_ref()
                .is_some_and(|settings| state.group(&settings.id).is_none());
            let leave = dialogs
                .leave
                .as_ref()
                .is_some_and(|leave| state.group(&leave.id).is_none());
            (settings, leave)
        };
        if gone.0
            && let Some(settings) = self.group_dialog.borrow_mut().settings.take()
        {
            settings.window.destroy();
        }
        if gone.1
            && let Some(leave) = self.group_dialog.borrow_mut().leave.take()
        {
            leave.window.destroy();
        }
        let added = std::mem::take(&mut self.state.borrow_mut().group.added);
        let mut dialogs = self.group_dialog.borrow_mut();
        let state = self.state.borrow();
        let busy = state.group.busy.as_deref();
        let error = state.group.error.as_deref().unwrap_or_default();
        if let Some(leave) = &dialogs.leave {
            leave.leave.set_label(if busy == Some("leave") {
                "Leaving…"
            } else {
                "Leave group"
            });
            leave.leave.set_sensitive(busy.is_none());
            leave.cancel.set_sensitive(busy.is_none());
            leave.error.set_label(error);
            leave.error.set_visible(!error.is_empty());
        }
        let Some(settings) = dialogs.settings.as_mut() else {
            return;
        };
        let Some(group) = state
            .group(&settings.id)
            .and_then(|direct| direct.group.as_ref())
        else {
            return;
        };
        let me = state.account.as_ref().map(|account| account.id.as_str());
        if added {
            settings.field.entry.set_text("");
        }
        let saved = group.name.clone().unwrap_or_default();
        settings
            .name
            .set_placeholder_text(Some(if group.name.is_some() {
                ""
            } else {
                &group.title
            }));
        settings.name.set_sensitive(busy.is_none());
        settings.save.set_label(if busy == Some("name") {
            "Saving…"
        } else {
            "Save name"
        });
        settings
            .save
            .set_sensitive(busy.is_none() && settings.name.text().trim() != saved);
        settings.count.set_label(&group.count_label());
        let full = group.full();
        settings.field.entry.set_placeholder_text(Some(if full {
            GROUP_FULL_PLACEHOLDER
        } else {
            "Add by username"
        }));
        settings.field.entry.set_sensitive(busy.is_none() && !full);
        settings.field.set_people(
            state
                .people
                .iter()
                .flatten()
                .filter(|person| !group.members.iter().any(|member| member.id == person.id))
                .map(mentions::Person::from)
                .collect(),
        );
        settings.add.set_label(if busy == Some("add") {
            "Adding…"
        } else {
            "Add"
        });
        settings
            .add
            .set_sensitive(busy.is_none() && !full && !settings.field.text().is_empty());
        settings.error.set_label(error);
        settings.error.set_visible(!error.is_empty());
        settings.leave.set_sensitive(busy.is_none());
        let shown = format!(
            "{:?}|{}|{:?}|{:?}",
            group
                .members
                .iter()
                .map(|member| (&member.id, &member.display_name, &member.username))
                .collect::<Vec<_>>(),
            group.owner_id,
            busy,
            me
        );
        if settings.shown == shown {
            return;
        }
        settings.shown = shown;
        while let Some(child) = settings.members.first_child() {
            settings.members.remove(&child);
        }
        for member in &group.members {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.add_css_class("managed-member");
            let avatar = AvatarView::new(30, false);
            avatar.set(
                &self.images,
                &Avatar::new(
                    &member.display_name,
                    member.avatar_id,
                    &member.avatar_asset,
                    &member.avatar_url,
                ),
            );
            row.append(&avatar.root);
            let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
            text.set_hexpand(true);
            text.append(&label(&member.display_name, &["strong"]));
            text.append(&label(
                &group.member_detail(member, me),
                &["muted", "small"],
            ));
            row.append(&text);
            if group.can_remove(&member.id, me) {
                let remove: gtk::Button = crate::app::named(
                    "GtkButton",
                    &format!("Remove {} from the group", member.display_name),
                );
                remove.set_child(Some(&label(
                    if busy == Some(member.id.as_str()) {
                        "Removing…"
                    } else {
                        "Remove"
                    },
                    &[],
                )));
                remove.add_css_class("remove");
                remove.set_valign(gtk::Align::Center);
                remove.set_sensitive(busy.is_none());
                let (weak, id, member) =
                    (Rc::downgrade(self), settings.id.clone(), member.id.clone());
                remove.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        let (id, member) = (id.clone(), member.clone());
                        glib::idle_add_local_once(move || {
                            app.change_group(&id, &member.clone(), GroupChange::Remove(member));
                        });
                    }
                });
                row.append(&remove);
            }
            settings.members.append(&row);
        }
    }
}
