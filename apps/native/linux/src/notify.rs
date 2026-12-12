//! Notifications, as on the egui desktop: the account feed shows system
//! notifications (not for the conversation you're reading) and a click opens
//! where they came from; spaces, channels and DMs have Notifications and Mute
//! menus on right-click, and muted ones show a bell-slash. A child of `app`.

use super::{App, State, popup};
use crate::images::Icon;
use caper_client::model::NotificationLevel;
use caper_client::notifications::{self, Change, Scope};
use caper_client::os_notifications::{Alert, Route};
use caper_client::worker::Command;
use chrono::Local;
use gtk::{gio, glib, prelude::*};
use std::rc::Rc;

/// A scope as a menu action target: `s:space`, `c:space:channel`, `d:id`.
fn encode(scope: &Scope) -> String {
    match scope {
        Scope::Account => "a".into(),
        Scope::Space(space) => format!("s:{space}"),
        Scope::Channel { space, channel } => format!("c:{space}:{channel}"),
        Scope::Direct(id) => format!("d:{id}"),
    }
}

fn decode(value: &str) -> Option<Scope> {
    let mut parts = value.splitn(3, ':');
    Some(match (parts.next()?, parts.next(), parts.next()) {
        ("a", None, None) => Scope::Account,
        ("s", Some(space), None) => Scope::Space(space.into()),
        ("c", Some(space), Some(channel)) => Scope::Channel {
            space: space.into(),
            channel: channel.into(),
        },
        ("d", Some(id), None) => Scope::Direct(id.into()),
        _ => return None,
    })
}

/// A menu choice, `kind|value|scope`, as the change it makes.
fn change(target: &str) -> Option<(Scope, Change)> {
    let mut parts = target.splitn(3, '|');
    let (kind, value, scope) = (parts.next()?, parts.next()?, decode(parts.next()?)?);
    let change = match kind {
        "level" => Change::Level(match value {
            "all" => Some(NotificationLevel::All),
            "mentions" => Some(NotificationLevel::Mentions),
            "nothing" => Some(NotificationLevel::Nothing),
            _ => None,
        }),
        "voice" => Change::VoiceStarted(match value {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }),
        "mute" => Change::Mute(match value {
            "off" => None,
            "forever" => Some(notifications::mute_value(None, chrono::Utc::now())),
            minutes => Some(notifications::mute_value(
                Some(minutes.parse().ok()?),
                chrono::Utc::now(),
            )),
        }),
        _ => return None,
    };
    Some((scope, change))
}

fn level_value(level: Option<NotificationLevel>) -> &'static str {
    match level {
        None => "default",
        Some(NotificationLevel::All) => "all",
        Some(NotificationLevel::Mentions) => "mentions",
        Some(NotificationLevel::Nothing) => "nothing",
    }
}

/// Whether the channel list leaves `channel` out: its space hides muted
/// channels and its own mute is on (not just its space's). The open channel
/// and your voice channel (`kept`) always show.
pub(super) fn hidden_channel(
    notifications: &notifications::Notifications,
    space: &str,
    channel: &str,
    kept: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    !kept && notifications.hidden_channel(space, channel, now)
}

impl State {
    /// The bell-slash tooltip for a muted scope: its own mute, or "Muted
    /// with the space" for a channel in a muted space.
    pub(super) fn muted_label(&self, scope: &Scope) -> Option<String> {
        let now = chrono::Utc::now();
        let notifications = &self.settings.notifications;
        match notifications.mute(scope, now) {
            Some(mute) => Some(notifications::mute_label(mute, &now.with_timezone(&Local))),
            None => notifications
                .muted(scope, now)
                .then(|| "Muted with the space".into()),
        }
    }
}

impl App {
    /// Installs the `notify.choose` action the scope menus use.
    pub(super) fn install_notification_actions(self: &Rc<Self>) {
        let group = gio::SimpleActionGroup::new();
        let action = gio::SimpleAction::new("choose", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(self);
        action.connect_activate(move |_, parameter| {
            if let (Some(app), Some((scope, change))) = (
                weak.upgrade(),
                parameter
                    .and_then(|value| value.get::<String>())
                    .and_then(|target| change(&target)),
            ) {
                app.change_notifications(scope, change);
                app.state.borrow_mut().layout += 1;
                app.render();
            }
        });
        group.add_action(&action);
        self.ui.window.insert_action_group("notify", Some(&group));
    }

    /// A sidebar row's options (…) button, named `name`, opening the same
    /// menu as a right-click. Shown while the row is hovered, selected or
    /// focused (`.row-options`). No tooltip: the sidebar is rebuilt while
    /// the menu is open, and the new button's tip would draw over it.
    pub(super) fn options_button(self: &Rc<Self>, name: &str, scope: &Scope) -> gtk::Button {
        let button: gtk::Button = crate::app::named("GtkButton", name);
        button.set_child(Some(&self.images.icon_image(Icon::More, "#b9bcbe", 16)));
        button.add_css_class("flat");
        button.add_css_class("row-action");
        button.add_css_class("row-options");
        button.set_valign(gtk::Align::Center);
        let (weak, scope) = (Rc::downgrade(self), scope.clone());
        button.connect_clicked(move |button| {
            if let Some(app) = weak.upgrade() {
                app.scope_menu(&scope, button.upcast_ref());
            }
        });
        button
    }

    /// Right-click opens `scope`'s Notifications and Mute menu.
    pub(super) fn scope_menu_on(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, scope: Scope) {
        let click = gtk::GestureClick::new();
        click.set_button(gtk::gdk::BUTTON_SECONDARY);
        let (weak, anchor) = (Rc::downgrade(self), widget.clone().upcast::<gtk::Widget>());
        click.connect_pressed(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            if let Some(app) = weak.upgrade() {
                app.scope_menu(&scope, &anchor);
            }
        });
        widget.add_controller(click);
    }

    fn scope_menu(self: &Rc<Self>, scope: &Scope, anchor: &gtk::Widget) {
        let menu = {
            let state = self.state.borrow();
            let menu = gio::Menu::new();
            // Owners' and members' management items come first, as on desktop.
            if let Some(admin) = Self::admin_menu(&state, scope) {
                menu.append_section(None, &admin);
            }
            Self::notification_sections(&state, scope, &menu);
            // A group's Group settings and Leave group, as on web.
            if let Some(group) = Self::group_menu(&state, scope) {
                menu.append_section(None, &group);
            }
            menu
        };
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        self.space_menu_actions(&popover, scope);
        popup(&popover, anchor);
    }

    /// A space menu's `space.hide-muted`, checked while the space hides its
    /// muted channels; choosing it saves the opposite, as its other
    /// notification overrides.
    pub(super) fn space_menu_actions(self: &Rc<Self>, popover: &gtk::PopoverMenu, scope: &Scope) {
        let Scope::Space(space) = scope else {
            return;
        };
        let hidden = self
            .state
            .borrow()
            .settings
            .notifications
            .hide_muted_channels(space);
        let action = gio::SimpleAction::new_stateful("hide-muted", None, &hidden.to_variant());
        let (weak, space) = (Rc::downgrade(self), space.clone());
        action.connect_activate(move |action, _| {
            let hide = !action
                .state()
                .and_then(|state| state.get::<bool>())
                .unwrap_or(false);
            action.set_state(&hide.to_variant());
            if let Some(app) = weak.upgrade() {
                app.change_notifications(
                    Scope::Space(space.clone()),
                    Change::HideMutedChannels(hide.then_some(true)),
                );
                app.state.borrow_mut().layout += 1;
                app.render();
            }
        });
        let group = gio::SimpleActionGroup::new();
        group.add_action(&action);
        popover.insert_action_group("space", Some(&group));
    }

    /// `scope`'s Notifications (and a space's When voice starts) and Mute
    /// items, appended to `menu` as sections; a note while they load or save.
    pub(super) fn notification_sections(state: &State, scope: &Scope, menu: &gio::Menu) {
        let settings = &state.settings.notifications;
        let now = chrono::Utc::now();
        let key = encode(scope);
        let item = |label: &str, kind: &str, value: &str, chosen: bool| {
            let item = gio::MenuItem::new(
                Some(&if chosen {
                    format!("✓  {label}")
                } else {
                    format!("    {label}")
                }),
                None,
            );
            item.set_action_and_target_value(
                Some("notify.choose"),
                Some(&format!("{kind}|{value}|{key}").to_variant()),
            );
            item
        };
        let submenu = |label: &str, items: &gio::Menu, icon: Icon| {
            let item = gio::MenuItem::new_submenu(Some(label), items);
            crate::images::set_menu_icon(&item, icon);
            item
        };
        // Changes while a save is in flight queue in `Notifications::begin`,
        // so rapid toggles never collapse the menu into a transient "Saving…" row.
        if !settings.ready() {
            let note = gio::MenuItem::new(
                Some(settings.load_error().unwrap_or("Loading…")),
                Some("notify.none"),
            );
            let notes = gio::Menu::new();
            notes.append_item(&note);
            menu.append_section(None, &notes);
            return;
        }
        let noun = match scope {
            Scope::Space(_) => "space",
            Scope::Channel { .. } => "channel",
            _ => "conversation",
        };
        let level = settings.level(scope);
        let top = gio::Menu::new();
        // A space's voice alert comes first, as on desktop.
        if matches!(scope, Scope::Space(_)) {
            let voice = gio::Menu::new();
            let current = settings.voice_started(scope);
            for (value, label, choice) in [
                ("default", "Default (account)", None),
                ("on", "On", Some(true)),
                ("off", "Off", Some(false)),
            ] {
                voice.append_item(&item(label, "voice", value, current == choice));
            }
            top.append_item(&submenu("Voice call alerts", &voice, Icon::BellRing));
        }
        if let Scope::Direct(_) = scope {
            let off = level == Some(NotificationLevel::Nothing);
            // A mute already silences all but @mentions, so a muted DM only
            // offers turning notifications back on.
            if off || settings.mute(scope, now).is_none() {
                let toggle = item(
                    if off {
                        "Turn on notifications"
                    } else {
                        "Turn off notifications"
                    },
                    "level",
                    if off { "default" } else { "nothing" },
                    false,
                );
                crate::images::set_menu_icon(&toggle, if off { Icon::Bell } else { Icon::BellOff });
                top.append_item(&toggle);
            }
        } else {
            let levels = gio::Menu::new();
            let inherited = settings.inherited(scope);
            for choice in [
                None,
                Some(NotificationLevel::All),
                Some(NotificationLevel::Mentions),
                Some(NotificationLevel::Nothing),
            ] {
                let label = choice.map_or_else(
                    || notifications::default_label(inherited),
                    |level| notifications::level_label(level).into(),
                );
                levels.append_item(&item(&label, "level", level_value(choice), level == choice));
            }
            top.append_item(&submenu("Notifications", &levels, Icon::Bell));
        }
        menu.append_section(None, &top);
        let mutes = gio::Menu::new();
        if let Some(mute) = settings.mute(scope, now) {
            let unmute = item(&format!("Unmute {noun}"), "mute", "off", false);
            crate::images::set_menu_icon(&unmute, Icon::Bell);
            mutes.append_item(&unmute);
            mutes.append_item(&gio::MenuItem::new(
                Some(&notifications::mute_label(mute, &now.with_timezone(&Local))),
                Some("notify.none"),
            ));
        } else {
            let presets = gio::Menu::new();
            for (label, minutes) in notifications::MUTE_PRESETS {
                let value = minutes.map_or_else(|| "forever".to_owned(), |m| m.to_string());
                presets.append_item(&item(label, "mute", &value, false));
            }
            mutes.append_item(&submenu(&format!("Mute {noun}"), &presets, Icon::BellOff));
        }
        if let Scope::Channel { space, .. } = scope
            && settings.mute(&Scope::Space(space.clone()), now).is_some()
        {
            mutes.append_item(&gio::MenuItem::new(
                Some("Muted with the space"),
                Some("notify.none"),
            ));
        }
        // Checked by the `space.hide-muted` action (`space_menu_actions`).
        if let Scope::Space(_) = scope {
            let hide = gio::MenuItem::new(Some("Hide muted channels"), Some("space.hide-muted"));
            crate::images::set_menu_icon(&hide, Icon::EyeOff);
            mutes.append_item(&hide);
        }
        menu.append_section(None, &mutes);
        if let Some(error) = settings.error(scope) {
            let errors = gio::Menu::new();
            errors.append_item(&gio::MenuItem::new(Some(error), Some("notify.none")));
            menu.append_section(None, &errors);
        }
    }

    /// The account feed: system notifications and live profile changes.
    pub(super) fn start_notifications(&self, state: &State) {
        if let Some(token) = state.token.clone() {
            self.worker.send(Command::StartNotifications {
                epoch: state.epoch,
                token,
            });
        }
    }

    /// A notification was clicked: go where it came from.
    pub(super) fn open_alert(self: &Rc<Self>, alert: Alert) {
        self.ui.window.present();
        self.close_forward();
        self.close_settings();
        let route = {
            let state = self.state.borrow();
            if state.token.is_none() || state.needs_profile() {
                return;
            }
            let known = alert.conversation_id.as_ref().map_or_else(
                || {
                    alert
                        .space_id
                        .as_ref()
                        .is_some_and(|space| state.spaces.iter().any(|item| &item.id == space))
                },
                |id| state.directs.iter().any(|direct| &direct.id == id),
            );
            let team = state
                .account
                .as_ref()
                .is_some_and(|account| account.feedback_team);
            alert.route(team, known)
        };
        match route {
            Some(Route::Direct(id)) => {
                self.open_direct(id);
                let state = self.state.borrow();
                self.load_directs(&state);
            }
            Some(Route::Channel { space, channel }) => {
                {
                    let mut state = self.state.borrow_mut();
                    if state.channel.as_deref() != Some(&channel) {
                        self.navigate(&mut state, Some(space), Some(channel));
                    }
                }
                self.render();
            }
            // As the Caper team: at the report, and in its thread.
            Some(Route::Visit(target)) => self.open_feedback_report(target, false),
            // As desktop: reload the spaces, then show the invitation.
            Some(Route::Invitation { space, channel }) => {
                let mut state = self.state.borrow_mut();
                let Some(token) = state.token.clone() else {
                    return;
                };
                state.navigation += 1;
                self.worker.send(Command::OpenInvitation {
                    epoch: state.epoch,
                    navigation: state.navigation,
                    token,
                    space,
                    channel,
                });
            }
            None => {}
        }
    }

    /// The window reads the open conversation only while it has focus, so
    /// a notification for it is suppressed then and shown otherwise.
    pub(super) fn renew_reading(&self) {
        let state = self.state.borrow();
        self.worker.showing(
            state
                .channel
                .as_deref()
                .filter(|_| self.ui.window.is_active() && state.page == Some(super::Page::Chat)),
        );
    }

    /// Redraws the sidebar and Settings when the next timed mute or Do Not
    /// Disturb ends; a sooner end than the one scheduled schedules again.
    pub(super) fn schedule_mute_expiry(self: &Rc<Self>) {
        let Some(delay) = self
            .state
            .borrow()
            .settings
            .notifications
            .next_expiry(chrono::Utc::now())
        else {
            return;
        };
        let delay = delay + std::time::Duration::from_millis(250);
        let due = std::time::Instant::now() + delay;
        if self
            .mute_timer
            .get()
            .is_some_and(|scheduled| scheduled <= due)
        {
            return;
        }
        self.mute_timer.set(Some(due));
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(delay, move || {
            if let Some(app) = weak.upgrade() {
                if app.mute_timer.get() == Some(due) {
                    app.mute_timer.set(None);
                }
                app.state.borrow_mut().layout += 1;
                app.render();
                app.render_settings();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_targets_round_trip_their_scope_and_change() {
        for scope in [
            Scope::Space("space1".into()),
            Scope::Channel {
                space: "space1".into(),
                channel: "chan1".into(),
            },
            Scope::Direct("dm1".into()),
        ] {
            let (back, change) = change(&format!("level|mentions|{}", encode(&scope))).unwrap();
            assert_eq!(back, scope);
            assert_eq!(change, Change::Level(Some(NotificationLevel::Mentions)));
        }
        assert_eq!(change("level|default|s:x").unwrap().1, Change::Level(None));
        assert_eq!(change("mute|off|d:x").unwrap().1, Change::Mute(None));
        assert_eq!(
            change("mute|forever|d:x").unwrap().1,
            Change::Mute(Some("forever".into()))
        );
        let Change::Mute(Some(until)) = change("mute|60|c:s:c").unwrap().1 else {
            panic!("a timed mute")
        };
        let until = chrono::DateTime::parse_from_rfc3339(&until).unwrap();
        let minutes = (until.with_timezone(&chrono::Utc) - chrono::Utc::now()).num_minutes();
        assert!((58..=60).contains(&minutes));
        assert_eq!(
            change("voice|off|s:x").unwrap().1,
            Change::VoiceStarted(Some(false))
        );
        assert!(change("mute|soon|d:x").is_none());
        assert!(change("level|all|x:y").is_none());
    }

    #[test]
    fn hide_muted_channels_leaves_out_only_channels_muted_on_their_own() {
        let settings = |hide: serde_json::Value| {
            notifications::Notifications::with_settings(
                serde_json::from_value(serde_json::json!({
                    "level": "all",
                    "mobile": "all",
                    "overrides": [
                        {"spaceId": "s1", "mutedUntil": "forever", "hideMutedChannels": hide},
                        {"spaceId": "s1", "channelId": "forever", "mutedUntil": "forever"},
                        {"spaceId": "s1", "channelId": "timed", "mutedUntil": "2026-11-30T13:00:00Z"},
                        {"spaceId": "s2", "channelId": "other", "mutedUntil": "forever"},
                    ],
                }))
                .unwrap(),
            )
        };
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-30T12:00:00Z")
            .unwrap()
            .to_utc();
        let on = settings(true.into());
        assert!(hidden_channel(&on, "s1", "forever", false, now));
        assert!(hidden_channel(&on, "s1", "timed", false, now));
        // Muted only with its space, kept open or in voice, another space's,
        // or after its mute ends: shown.
        assert!(!hidden_channel(&on, "s1", "plain", false, now));
        assert!(!hidden_channel(&on, "s1", "forever", true, now));
        assert!(!hidden_channel(&on, "s2", "other", false, now));
        let later = now + chrono::Duration::hours(2);
        assert!(!hidden_channel(&on, "s1", "timed", false, later));
        // Off, or left out by an older server: everything shows.
        for off in [serde_json::Value::Null, false.into()] {
            assert!(!hidden_channel(&settings(off), "s1", "forever", false, now));
        }
    }
}
