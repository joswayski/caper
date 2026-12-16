//! Space roles and channel permissions, as on web: Space settings' Roles
//! (create from a template, edit the name, color and permission toggles,
//! delete, reorder) and Audit log, each member's Roles in its member list,
//! and Channel settings' Permissions (three-state overwrites per channel bit
//! and a Read-only preset). Controls follow the bits the API sends
//! (`caper_client::permissions`); the API checks them again. A child of `app`.

use super::admin::{button, heading, hint};
use super::{App, State, clear};
use crate::ui::label;
use caper_client::model::{AuditEntry, Member, Overwrite, OverwriteKind, Role};
use caper_client::permissions::{self, Scope, Setting};
use caper_client::worker::{Command, RolesOperation, RolesResult};
use gtk::{glib, prelude::*};
use std::rc::Rc;

/// The roles, overwrites and audit log the open settings window shows.
#[derive(Default)]
pub(super) struct Roles {
    /// The settings window's lifetime: older answers are dropped.
    request: u64,
    space: Option<String>,
    /// Channel settings' channel; `None` in Space settings.
    channel: Option<String>,
    /// A change is in flight.
    busy: bool,
    error: Option<String>,
    /// The role open in the editor.
    editing: Option<String>,
    /// The channel's overwrites, once loaded.
    overwrites: Option<Vec<Overwrite>>,
    /// Overwrites added here and not saved yet (everything inherits).
    added: Vec<Overwrite>,
    audit: Vec<AuditEntry>,
    audit_next: Option<String>,
    audit_loading: bool,
    audit_loaded: bool,
    audit_action: Option<String>,
    audit_channel: Option<String>,
}

/// `text` in a role's color, as Pango markup.
pub(super) fn colored(text: &str, color: u32) -> String {
    format!(
        "<span foreground=\"{}\">{}</span>",
        permissions::hex(color),
        glib::markup_escape_text(text)
    )
}

/// A role's color dot (neutral without one).
fn dot(color: Option<u32>) -> gtk::Label {
    let dot = label("", &["role-dot"]);
    dot.set_markup(&format!(
        "<span foreground=\"{}\">●</span>",
        color.map_or_else(|| "#8F919C".to_owned(), permissions::hex)
    ));
    dot
}

impl App {
    /// Space settings (`channel: None`) or Channel settings opened: its
    /// audit log or overwrites load, when your bits let you read them.
    pub(super) fn open_roles(&self, state: &mut State, channel: Option<String>) {
        let request = state.roles.request + 1;
        state.roles = Roles {
            request,
            space: state.space.clone(),
            channel: channel.clone(),
            ..Roles::default()
        };
        match channel {
            Some(channel) if state.can(permissions::VIEW_SETTINGS | permissions::MANAGE_ROLES) => {
                self.roles_op(state, RolesOperation::LoadOverwrites { channel });
            }
            None if state.can(permissions::VIEW_AUDIT_LOG) => {
                state.roles.audit_loading = true;
                self.roles_op(
                    state,
                    RolesOperation::LoadAudit {
                        before: None,
                        action: None,
                        channel_id: None,
                    },
                );
            }
            _ => {}
        }
    }

    fn roles_op(&self, state: &mut State, operation: RolesOperation) {
        let (Some(token), Some(space)) = (state.token.clone(), state.roles.space.clone()) else {
            return;
        };
        if !matches!(
            operation,
            RolesOperation::LoadOverwrites { .. } | RolesOperation::LoadAudit { .. }
        ) {
            state.roles.busy = true;
            state.roles.error = None;
        }
        self.worker.send(Command::Roles {
            epoch: state.epoch,
            request: state.roles.request,
            token,
            space,
            operation,
        });
    }

    /// Sends `operation` and redraws the settings window's lists.
    fn roles_change(self: &Rc<Self>, operation: RolesOperation) {
        {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            self.roles_op(&mut state, operation);
            state.admin.revision += 1;
        }
        self.update_roles();
    }

    /// Redraws once the click being handled is over: its button goes.
    fn update_roles(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.render_admin();
            }
        });
    }

    /// A finished `Command::Roles`.
    pub(super) fn roles_result(
        &self,
        state: &mut State,
        request: u64,
        space: &str,
        result: Result<RolesResult, String>,
    ) {
        if request != state.roles.request || state.roles.space.as_deref() != Some(space) {
            return;
        }
        state.admin.revision += 1;
        let detail = match result {
            Err(error) => {
                let roles = &mut state.roles;
                roles.busy = false;
                roles.audit_loading = false;
                roles.error = Some(if error.trim().is_empty() {
                    "Couldn’t save the change. Try again.".into()
                } else {
                    error
                });
                return;
            }
            Ok(RolesResult::Saved { role, detail }) => {
                state.roles.busy = false;
                state.roles.editing = role;
                detail
            }
            Ok(RolesResult::MemberRoles {
                member,
                role_ids,
                detail,
            }) => {
                state.roles.busy = false;
                for item in &mut state.admin.members {
                    if item.id == member {
                        item.role_ids.clone_from(&role_ids);
                    }
                }
                detail
            }
            Ok(RolesResult::Overwrites {
                channel,
                overwrites,
            }) => {
                let roles = &mut state.roles;
                if roles.channel.as_deref() == Some(channel.as_str()) {
                    roles.busy = false;
                    roles.added.retain(|added| {
                        !overwrites
                            .iter()
                            .any(|item| item.kind == added.kind && item.id == added.id)
                    });
                    roles.overwrites = Some(overwrites);
                }
                return;
            }
            Ok(RolesResult::Audit { before, page }) => {
                let roles = &mut state.roles;
                if before.is_none() {
                    roles.audit = page.entries;
                } else {
                    roles.audit.extend(page.entries);
                }
                roles.audit_next = page.next;
                roles.audit_loading = false;
                roles.audit_loaded = true;
                return;
            }
        };
        let mut detail = *detail;
        if state.space.as_deref() == Some(detail.space.id.as_str()) {
            if let Some(previous) = &state.detail {
                detail.keep_permissions(previous);
            }
            state.detail = Some(detail);
            state.layout += 1;
        }
    }

    /// `space.permissions`: the spaces list and the open space reload for
    /// fresh bits, and open channel permissions with them.
    pub(super) fn permissions_changed(&self, state: &mut State) {
        self.request_membership(state, true);
        if let Some(channel) = state.roles.channel.clone()
            && state.admin.dialog.is_some()
            && state.can(permissions::VIEW_SETTINGS | permissions::MANAGE_ROLES)
        {
            self.roles_op(state, RolesOperation::LoadOverwrites { channel });
        }
    }

    // ---------------------------------------------------------------------
    // Space settings: Roles.

    pub(super) fn build_roles(self: &Rc<Self>, body: &gtk::Box) -> gtk::Box {
        body.append(&heading("Roles"));
        body.append(&hint(permissions::ROLES_NOTE));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        body.append(&root);
        root
    }

    pub(super) fn render_roles(self: &Rc<Self>, state: &State, root: &gtk::Box) {
        clear(root);
        let Some(detail) = state.detail.as_ref() else {
            return;
        };
        let me = state.me();
        let rank = state.rank();
        let roles = &state.roles;
        if detail.can(me, permissions::MANAGE_ROLES) {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let templates = &permissions::catalog().templates;
            let mut names = vec!["Blank role"];
            names.extend(templates.iter().map(|template| template.name.as_str()));
            let template: gtk::DropDown = crate::app::named("GtkDropDown", "Role template");
            template.set_model(Some(&gtk::StringList::new(&names)));
            template.set_hexpand(true);
            let create = button("Create role", "primary");
            create.set_sensitive(!roles.busy);
            let (weak, picker) = (Rc::downgrade(self), template.clone());
            create.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let template = (picker.selected() as usize)
                    .checked_sub(1)
                    .and_then(|index| permissions::catalog().templates.get(index));
                app.roles_change(RolesOperation::CreateRole {
                    // A template names the role when the name is empty.
                    name: if template.is_some() {
                        String::new()
                    } else {
                        "New role".into()
                    },
                    color: None,
                    template: template.map(|template| template.key.clone()),
                });
            });
            row.append(&template);
            row.append(&create);
            root.append(&row);
        }
        if let Some(error) = &roles.error {
            let error = label(error, &["error", "small"]);
            error.set_wrap(true);
            root.append(&error);
        }
        // Member counts only when every member is loaded.
        let complete = detail
            .member_count
            .is_none_or(|count| usize::try_from(count).is_ok_and(|n| n <= detail.members.len()));
        let ordered: Vec<&Role> = detail.roles.iter().filter(|role| !role.everyone).collect();
        for role in &detail.roles {
            let editable = detail.can_edit_role(role, me, rank);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.add_css_class("role-row");
            line.append(&dot(role.color));
            let name = label(&role.name, &["strong"]);
            name.set_hexpand(true);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            line.append(&name);
            let count = if role.everyone {
                Some("Everyone".to_owned())
            } else if complete {
                let n = detail
                    .members
                    .iter()
                    .filter(|member| member.role_ids.contains(&role.id))
                    .count();
                Some(format!("{n} {}", if n == 1 { "member" } else { "members" }))
            } else {
                None
            };
            if let Some(count) = count {
                line.append(&label(&count, &["muted", "small"]));
            }
            if editable && !role.everyone {
                let at = ordered.iter().position(|item| item.id == role.id);
                for (up, icon, text) in [
                    (true, crate::images::Icon::ChevronUp, "Move up"),
                    (false, crate::images::Icon::ChevronDown, "Move down"),
                ] {
                    // Roles at or above your rank keep their places.
                    let target = at.and_then(|at| {
                        if up {
                            at.checked_sub(1)
                                .filter(|above| ordered[*above].position < rank)
                        } else {
                            Some(at + 1).filter(|below| *below < ordered.len())
                        }
                        .map(|other| (at, other))
                    });
                    let move_button: gtk::Button =
                        crate::app::named("GtkButton", &format!("{text}: {}", role.name));
                    move_button.set_child(Some(&self.images.icon_image(icon, "#b9bcbe", 14)));
                    move_button.set_tooltip_text(Some(text));
                    move_button.add_css_class("flat");
                    move_button.add_css_class("tool");
                    move_button.set_sensitive(target.is_some() && !roles.busy);
                    let mut order: Vec<String> =
                        ordered.iter().map(|item| item.id.clone()).collect();
                    if let Some((a, b)) = target {
                        order.swap(a, b);
                    }
                    let weak = Rc::downgrade(self);
                    move_button.connect_clicked(move |_| {
                        if let Some(app) = weak.upgrade() {
                            app.roles_change(RolesOperation::OrderRoles {
                                roles: order.clone(),
                            });
                        }
                    });
                    line.append(&move_button);
                }
            }
            let open = roles.editing.as_deref() == Some(role.id.as_str());
            let toggle = button(
                match (open, editable) {
                    (true, _) => "Close",
                    (false, true) => "Edit",
                    (false, false) => "View",
                },
                "flat",
            );
            // Edit, View and Close take the same room, so the arrows stay.
            toggle.set_width_request(64);
            let (weak, id) = (Rc::downgrade(self), role.id.clone());
            toggle.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                {
                    let mut state = app.state.borrow_mut();
                    state.roles.editing = (!open).then(|| id.clone());
                    state.roles.error = None;
                    state.admin.revision += 1;
                }
                app.update_roles();
            });
            line.append(&toggle);
            root.append(&line);
            if open {
                root.append(&self.role_editor(state, role, editable));
            }
        }
    }

    /// A role's name, color and permission toggles. Read-only for roles at
    /// or above your rank; toggles for bits you don't hold are disabled.
    fn role_editor(self: &Rc<Self>, state: &State, role: &Role, editable: bool) -> gtk::Box {
        let editor = gtk::Box::new(gtk::Orientation::Vertical, 8);
        editor.add_css_class("role-editor");
        let held = state
            .detail
            .as_ref()
            .map_or(0, |detail| detail.space.bits(state.me()));
        let busy = state.roles.busy;
        editor.append(&label("Role name", &["field", "plain"]));
        let name: gtk::Entry = crate::app::named("GtkEntry", "Role name");
        name.set_text(&role.name);
        name.set_max_length(100);
        // `@everyone` keeps its name.
        name.set_editable(editable && !role.everyone);
        editor.append(&name);
        let color = gtk::Entry::new();
        if !role.everyone {
            editor.append(&label("Color", &["field", "plain"]));
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            color.set_text(&role.color.map(permissions::hex).unwrap_or_default());
            color.set_placeholder_text(Some("No color"));
            color.set_max_length(7);
            color.set_width_chars(9);
            color.set_editable(editable);
            line.append(&color);
            for swatch in permissions::SWATCHES {
                let pick: gtk::Button =
                    crate::app::named("GtkButton", &format!("Color {}", permissions::hex(swatch)));
                pick.set_child(Some(&dot(Some(swatch))));
                pick.add_css_class("flat");
                pick.add_css_class("tool");
                pick.set_sensitive(editable);
                let entry = color.clone();
                pick.connect_clicked(move |_| entry.set_text(&permissions::hex(swatch)));
                line.append(&pick);
            }
            let none = button("None", "flat");
            none.set_sensitive(editable);
            let entry = color.clone();
            none.connect_clicked(move |_| entry.set_text(""));
            line.append(&none);
            editor.append(&line);
        }
        let mut checks = Vec::new();
        for (scope, title) in [(Scope::Space, "Space"), (Scope::Channel, "Channels")] {
            let section = label(title, &["section"]);
            section.set_margin_top(6);
            editor.append(&section);
            for permission in permissions::in_scope(scope) {
                let flag = permission.flag();
                let check = gtk::CheckButton::new();
                check.set_active(role.permissions & flag != 0);
                check.set_sensitive(editable && held & flag != 0);
                let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
                text.append(&label(&permission.label, &[]));
                let description = label(&permission.description, &["muted", "small"]);
                description.set_wrap(true);
                text.append(&description);
                check.set_child(Some(&text));
                editor.append(&check);
                checks.push((flag, check));
            }
        }
        if !editable {
            editor.append(&hint("You can only change roles below your highest role."));
            return editor;
        }
        let error = label("", &["error", "small"]);
        error.set_visible(false);
        editor.append(&error);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_halign(gtk::Align::End);
        if !role.everyone {
            let delete = button("Delete role", "destructive-action");
            delete.set_sensitive(!busy);
            let (weak, id, title) = (Rc::downgrade(self), role.id.clone(), role.name.clone());
            delete.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.confirm_delete_role(id.clone(), &title);
                }
            });
            actions.append(&delete);
        }
        let save = button("Save role", "primary");
        save.set_sensitive(!busy);
        let checks = Rc::new(checks);
        let weak = Rc::downgrade(self);
        let saved = role.clone();
        save.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let picked = match permissions::parse_hex(&color.text()) {
                Ok(picked) => picked,
                Err(message) => {
                    error.set_label(message);
                    error.set_visible(true);
                    return;
                }
            };
            let bits = checks
                .iter()
                .fold(saved.permissions, |bits, (flag, check)| {
                    if check.is_active() {
                        bits | flag
                    } else {
                        bits & !flag
                    }
                });
            let text = name.text().trim().to_owned();
            if !saved.everyone && text.is_empty() {
                error.set_label("Give the role a name.");
                error.set_visible(true);
                return;
            }
            app.roles_change(RolesOperation::UpdateRole {
                role: saved.id.clone(),
                name: (!saved.everyone && text != saved.name).then_some(text),
                color: (!saved.everyone && picked != saved.color).then_some(picked),
                permissions: (bits != saved.permissions).then_some(bits),
            });
        });
        actions.append(&save);
        editor.append(&actions);
        editor
    }

    fn confirm_delete_role(self: &Rc<Self>, role: String, name: &str) {
        let parent = self
            .admin_window
            .borrow()
            .as_ref()
            .map(|window| window.window.clone());
        #[allow(deprecated)]
        let dialog = gtk::MessageDialog::builder()
            .modal(true)
            .message_type(gtk::MessageType::Question)
            .text(format!("Delete {name}?"))
            .secondary_text(permissions::DELETE_ROLE_NOTE)
            .build();
        dialog.set_transient_for(parent.as_ref());
        dialog.add_css_class("caper");
        #[allow(deprecated)]
        {
            dialog.add_button("Cancel", gtk::ResponseType::Cancel);
            dialog.add_button("Delete role", gtk::ResponseType::Accept);
            if let Some(button) = dialog.widget_for_response(gtk::ResponseType::Accept) {
                button.add_css_class("destructive-action");
            }
        }
        let weak = Rc::downgrade(self);
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept
                && let Some(app) = weak.upgrade()
            {
                app.roles_change(RolesOperation::DeleteRole { role: role.clone() });
            }
            dialog.destroy();
        });
        dialog.present();
    }

    /// A member's "Roles" menu in Space settings: a check per role you can
    /// give or take away (Manage roles, below your rank).
    pub(super) fn member_roles_button(
        self: &Rc<Self>,
        state: &State,
        member: &Member,
    ) -> Option<gtk::MenuButton> {
        let detail = state.detail.as_ref()?;
        // Only people below you: never the owner or someone above you.
        if detail.member_rank(member) >= state.rank() {
            return None;
        }
        let assignable = detail.assignable_roles(state.me(), state.rank());
        if assignable.is_empty() {
            return None;
        }
        let menu = gtk::MenuButton::builder()
            .label("Roles")
            .valign(gtk::Align::Center)
            .sensitive(!state.roles.busy)
            .build();
        menu.add_css_class("flat");
        crate::app::rename(
            menu.upcast_ref(),
            &format!("Roles for {}", member.display_name),
        );
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for role in assignable {
            let check = gtk::CheckButton::new();
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.append(&dot(role.color));
            line.append(&label(&role.name, &[]));
            check.set_child(Some(&line));
            check.set_active(member.role_ids.contains(&role.id));
            let (weak, member, role) = (Rc::downgrade(self), member.id.clone(), role.id.clone());
            check.connect_toggled(move |check| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let held = {
                    let state = app.state.borrow();
                    state
                        .admin
                        .members
                        .iter()
                        .find(|item| item.id == member)
                        .map(|item| item.role_ids.clone())
                };
                let Some(mut roles) = held else {
                    return;
                };
                roles.retain(|id| *id != role);
                if check.is_active() {
                    roles.push(role.clone());
                }
                app.roles_change(RolesOperation::SetMemberRoles {
                    member: member.clone(),
                    roles,
                });
            });
            list.append(&check);
        }
        popover.set_child(Some(&list));
        crate::ui::hands(&popover);
        crate::ui::arrive(&popover);
        menu.set_popover(Some(&popover));
        Some(menu)
    }

    // ---------------------------------------------------------------------
    // Space settings: Audit log.

    pub(super) fn build_audit(self: &Rc<Self>, body: &gtk::Box) -> gtk::Box {
        body.append(&heading("Audit log"));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        body.append(&root);
        root
    }

    pub(super) fn render_audit(self: &Rc<Self>, state: &State, root: &gtk::Box) {
        clear(root);
        let roles = &state.roles;
        let filters = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let category_labels: Vec<&str> = permissions::AUDIT_CATEGORIES
            .iter()
            .map(|(_, label)| *label)
            .collect();
        let category_drop = gtk::DropDown::from_strings(&category_labels);
        let active_cat = roles
            .audit_action
            .as_deref()
            .and_then(|key| {
                permissions::AUDIT_CATEGORIES
                    .iter()
                    .position(|(k, _)| *k == key)
            })
            .unwrap_or(0);
        category_drop.set_selected(active_cat as u32);
        category_drop.set_sensitive(!roles.audit_loading);
        {
            let weak = Rc::downgrade(self);
            category_drop.connect_selected_notify(move |drop| {
                let idx = drop.selected() as usize;
                let next_action = permissions::AUDIT_CATEGORIES
                    .get(idx)
                    .map(|(k, _)| *k)
                    .filter(|k| !k.is_empty())
                    .map(str::to_owned);
                let Some(app) = weak.upgrade() else { return };
                {
                    let mut state = app.state.borrow_mut();
                    if state.roles.audit_action == next_action {
                        return;
                    }
                    state.roles.request += 1;
                    state.roles.audit_action = next_action.clone();
                    state.roles.audit.clear();
                    state.roles.audit_next = None;
                    state.roles.audit_loading = true;
                    state.roles.audit_loaded = false;
                    let channel_id = state.roles.audit_channel.clone();
                    app.roles_op(
                        &mut state,
                        RolesOperation::LoadAudit {
                            before: None,
                            action: next_action,
                            channel_id,
                        },
                    );
                    state.admin.revision += 1;
                }
                app.update_roles();
            });
        }
        filters.append(&category_drop);
        if let Some(detail) = &state.detail
            && !detail.channels.is_empty()
        {
            let mut ch_labels = vec!["All channels".to_owned()];
            let mut ch_ids: Vec<Option<String>> = vec![None];
            for ch in &detail.channels {
                ch_labels.push(format!("#{}", ch.name));
                ch_ids.push(Some(ch.id.clone()));
            }
            let ch_refs: Vec<&str> = ch_labels.iter().map(String::as_str).collect();
            let ch_drop = gtk::DropDown::from_strings(&ch_refs);
            let active_ch = ch_ids
                .iter()
                .position(|id| *id == roles.audit_channel)
                .unwrap_or(0);
            ch_drop.set_selected(active_ch as u32);
            ch_drop.set_sensitive(!roles.audit_loading);
            let weak = Rc::downgrade(self);
            ch_drop.connect_selected_notify(move |drop| {
                let next_channel = ch_ids.get(drop.selected() as usize).cloned().flatten();
                let Some(app) = weak.upgrade() else { return };
                {
                    let mut state = app.state.borrow_mut();
                    if state.roles.audit_channel == next_channel {
                        return;
                    }
                    state.roles.request += 1;
                    state.roles.audit_channel = next_channel.clone();
                    state.roles.audit.clear();
                    state.roles.audit_next = None;
                    state.roles.audit_loading = true;
                    state.roles.audit_loaded = false;
                    let action = state.roles.audit_action.clone();
                    app.roles_op(
                        &mut state,
                        RolesOperation::LoadAudit {
                            before: None,
                            action,
                            channel_id: next_channel,
                        },
                    );
                    state.admin.revision += 1;
                }
                app.update_roles();
            });
            filters.append(&ch_drop);
        }
        root.append(&filters);
        let filtered = roles.audit_action.is_some() || roles.audit_channel.is_some();
        if roles.audit.is_empty() {
            if roles.audit_loading {
                root.append(&hint("Loading the audit log…"));
            } else if roles.audit_loaded {
                root.append(&hint(if filtered {
                    "No matching events."
                } else {
                    "No changes yet."
                }));
            } else if let Some(error) = &roles.error {
                root.append(&label(error, &["error", "small"]));
            }
        }
        for entry in &roles.audit {
            let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let sentence = label(&permissions::audit_sentence(entry), &[]);
            sentence.set_wrap(true);
            head.append(&sentence);
            head.append(&label(&permissions::audit_time(entry), &["muted", "small"]));
            if entry.changes.is_empty() {
                // In line with the expanders' text, past their arrow.
                head.set_margin_start(16);
                head.add_css_class("audit-entry");
                root.append(&head);
                continue;
            }
            let changes = gtk::Box::new(gtk::Orientation::Vertical, 2);
            changes.set_margin_start(18);
            for change in &entry.changes {
                let line = label(&permissions::change_line(change), &["muted", "small"]);
                line.set_wrap(true);
                line.set_selectable(true);
                changes.append(&line);
            }
            let expander = gtk::Expander::builder()
                .label_widget(&head)
                .child(&changes)
                .build();
            expander.add_css_class("audit-entry");
            root.append(&expander);
        }
        if let Some(before) = roles.audit_next.clone() {
            let more = button(
                if roles.audit_loading {
                    "Loading…"
                } else {
                    "Load more"
                },
                "flat",
            );
            more.set_halign(gtk::Align::Start);
            more.set_sensitive(!roles.audit_loading);
            let weak = Rc::downgrade(self);
            more.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                {
                    let mut state = app.state.borrow_mut();
                    state.roles.audit_loading = true;
                    let action = state.roles.audit_action.clone();
                    let channel_id = state.roles.audit_channel.clone();
                    app.roles_op(
                        &mut state,
                        RolesOperation::LoadAudit {
                            before: Some(before.clone()),
                            action,
                            channel_id,
                        },
                    );
                    state.admin.revision += 1;
                }
                app.update_roles();
            });
            root.append(&more);
        }
    }

    // ---------------------------------------------------------------------
    // Channel settings: Permissions.

    pub(super) fn build_overwrites(self: &Rc<Self>, body: &gtk::Box) -> gtk::Box {
        body.append(&heading("Permissions"));
        body.append(&hint(permissions::OVERWRITES_NOTE));
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&root);
        root
    }

    pub(super) fn render_overwrites(self: &Rc<Self>, state: &State, root: &gtk::Box) {
        clear(root);
        let (Some(detail), Some(channel)) = (state.detail.as_ref(), state.roles.channel.clone())
        else {
            return;
        };
        let roles = &state.roles;
        let Some(saved) = &roles.overwrites else {
            root.append(&match &roles.error {
                Some(error) => label(error, &["error", "small"]),
                None => hint("Loading permissions…"),
            });
            return;
        };
        let manage = detail.can(state.me(), permissions::MANAGE_ROLES);
        let held = detail.space.bits(state.me());
        let busy = roles.busy;
        let mut all = saved.clone();
        all.extend(roles.added.iter().cloned());
        let list = detail.ordered_overwrites(&all);
        if let Some(error) = &roles.error {
            let error = label(error, &["error", "small"]);
            error.set_wrap(true);
            root.append(&error);
        }
        if manage {
            let tools = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            // Nobody posts unless a role or person is allowed to.
            let read_only = button("Make read-only", "");
            let everyone = list.first().cloned();
            read_only.set_sensitive(
                !busy
                    && held & permissions::SEND_MESSAGES != 0
                    && everyone.as_ref().is_some_and(|item| {
                        item.setting(permissions::SEND_MESSAGES) != Setting::Deny
                    }),
            );
            let (weak, target) = (Rc::downgrade(self), channel.clone());
            read_only.connect_clicked(move |_| {
                let (Some(app), Some(mut everyone)) = (weak.upgrade(), everyone.clone()) else {
                    return;
                };
                everyone.make_read_only();
                app.roles_change(RolesOperation::SetOverwrite {
                    channel: target.clone(),
                    kind: everyone.kind,
                    id: everyone.id.clone(),
                    allow: everyone.allow,
                    deny: everyone.deny,
                });
            });
            tools.append(&read_only);
            // Roles and loaded members without an overwrite yet.
            let mut candidates: Vec<Overwrite> = detail
                .roles
                .iter()
                .filter(|role| !role.everyone)
                .map(|role| (OverwriteKind::Role, role.id.clone(), role.name.clone()))
                .chain(detail.members.iter().map(|member| {
                    (
                        OverwriteKind::Member,
                        member.id.clone(),
                        member.display_name.clone(),
                    )
                }))
                .filter(|(kind, id, _)| {
                    !list.iter().any(|item| item.kind == *kind && item.id == *id)
                })
                .map(|(kind, id, name)| Overwrite {
                    kind,
                    id,
                    allow: 0,
                    deny: 0,
                    name,
                })
                .collect();
            candidates.truncate(200);
            if !candidates.is_empty() {
                let names: Vec<String> = candidates
                    .iter()
                    .map(|item| match item.kind {
                        OverwriteKind::Role => format!("@{}", item.name),
                        OverwriteKind::Member => item.name.clone(),
                    })
                    .collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let picker: gtk::DropDown =
                    crate::app::named("GtkDropDown", "Add a role or member");
                picker.set_model(Some(&gtk::StringList::new(&names)));
                picker.set_hexpand(true);
                let add = button("Add", "");
                let (weak, choice) = (Rc::downgrade(self), picker.clone());
                add.connect_clicked(move |_| {
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    let Some(item) = candidates.get(choice.selected() as usize).cloned() else {
                        return;
                    };
                    {
                        let mut state = app.state.borrow_mut();
                        state.roles.added.push(item);
                        state.admin.revision += 1;
                    }
                    app.update_roles();
                });
                tools.append(&picker);
                tools.append(&add);
            }
            root.append(&tools);
        }
        for (index, overwrite) in list.into_iter().enumerate() {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
            card.add_css_class("overwrite");
            let title = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let name = match overwrite.kind {
                OverwriteKind::Role => {
                    if let Some(role) = detail.role(&overwrite.id) {
                        title.append(&dot(role.color));
                    }
                    label(&overwrite.name, &["strong"])
                }
                OverwriteKind::Member => {
                    let name = label(&overwrite.name, &["strong"]);
                    title.append(&name);
                    let kind = label("Member", &["muted", "small"]);
                    kind.set_hexpand(true);
                    kind.set_xalign(0.0);
                    title.append(&kind);
                    name
                }
            };
            if overwrite.kind == OverwriteKind::Role {
                name.set_hexpand(true);
                name.set_xalign(0.0);
                title.append(&name);
            }
            // `@everyone` stays; the others can be removed.
            if manage && index > 0 {
                let remove = button("Remove", "remove");
                remove.set_sensitive(!busy);
                let (weak, target, item) =
                    (Rc::downgrade(self), channel.clone(), overwrite.clone());
                remove.connect_clicked(move |_| {
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    let local = {
                        let mut state = app.state.borrow_mut();
                        let before = state.roles.added.len();
                        state
                            .roles
                            .added
                            .retain(|added| !(added.kind == item.kind && added.id == item.id));
                        state.admin.revision += 1;
                        before != state.roles.added.len()
                    };
                    if local {
                        app.update_roles();
                    } else {
                        app.roles_change(RolesOperation::SetOverwrite {
                            channel: target.clone(),
                            kind: item.kind,
                            id: item.id.clone(),
                            allow: 0,
                            deny: 0,
                        });
                    }
                });
                title.append(&remove);
            }
            card.append(&title);
            for permission in permissions::in_scope(Scope::Channel) {
                let flag = permission.flag();
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
                text.set_hexpand(true);
                text.append(&label(&permission.label, &[]));
                let description = label(&permission.description, &["muted", "small"]);
                description.set_wrap(true);
                text.append(&description);
                row.append(&text);
                let group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                group.add_css_class("linked");
                group.add_css_class("tri-state");
                group.set_valign(gtk::Align::Center);
                let current = overwrite.setting(flag);
                let enabled = manage && !busy && held & flag != 0;
                let mut first: Option<gtk::ToggleButton> = None;
                for setting in Setting::ALL {
                    let toggle: gtk::ToggleButton = crate::app::named(
                        "GtkToggleButton",
                        &format!("{}: {}", permission.label, setting.label()),
                    );
                    toggle.set_label(setting.label());
                    toggle.add_css_class(match setting {
                        Setting::Deny => "deny",
                        Setting::Inherit => "inherit",
                        Setting::Allow => "allow",
                    });
                    toggle.set_group(first.as_ref());
                    toggle.set_active(current == setting);
                    toggle.set_sensitive(enabled);
                    let (weak, target, item) =
                        (Rc::downgrade(self), channel.clone(), overwrite.clone());
                    toggle.connect_toggled(move |toggle| {
                        if !toggle.is_active() || setting == current {
                            return;
                        }
                        let Some(app) = weak.upgrade() else {
                            return;
                        };
                        let mut item = item.clone();
                        item.set(flag, setting);
                        app.roles_change(RolesOperation::SetOverwrite {
                            channel: target.clone(),
                            kind: item.kind,
                            id: item.id.clone(),
                            allow: item.allow,
                            deny: item.deny,
                        });
                    });
                    group.append(&toggle);
                    first.get_or_insert(toggle);
                }
                row.append(&group);
                card.append(&row);
            }
            root.append(&card);
        }
    }
}
