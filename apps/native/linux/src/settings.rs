//! Settings, the one screen every client shares: Profile (Edit profile),
//! Typing status, Appearance, Notifications (Do Not Disturb, "Notify me about" and voice
//! starting), Voice & audio, Startup (launch at login, and keeping Caper
//! running when its window closes), Privacy & blocked accounts (with Delete
//! account), About (version, updates, What's new), Log out and Quit Caper.
//! Your name in the account bar opens the status menu. Account
//! choices save as soon as they change and revert with an inline error. A
//! child of `app`.

use super::{App, State};
use crate::app::named;
use crate::images::{Avatar, AvatarView, Icon};
use crate::ui::label;
use caper_client::dates::{self, DateFormat, TimeFormat};
use caper_client::model::{DELETE_ACCOUNT_URL, DM_PRIVACY, NotificationLevel, TypingStatus};
use caper_client::notifications::{self, Change, PAUSE_PRESETS, STATUS_ERROR, Scope, Status};
use caper_client::typing_status;
use caper_client::worker::AccountOperation;
use gtk::{glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static ACTIVE_THEME: RefCell<Rc<caper_client::themes::ThemeDocument>> =
        RefCell::new(Rc::new(caper_client::themes::obsidian()));
}

/// The active theme (`obsidian`, `paper`, or custom `.capertheme.json`) for
/// Pango markup, GTK TextTags, icons, and Cairo drawing outside CSS.
pub(crate) fn active_theme() -> Rc<caper_client::themes::ThemeDocument> {
    ACTIVE_THEME.with(|theme| Rc::clone(&theme.borrow()))
}

/// Borrows the active theme without cloning the full `ThemeDocument`.
pub(crate) fn with_active_theme<R>(f: impl FnOnce(&caper_client::themes::ThemeDocument) -> R) -> R {
    ACTIVE_THEME.with(|theme| f(&theme.borrow()))
}

/// Active theme identifier, without cloning the full `ThemeDocument`.
pub(crate) fn active_theme_id() -> String {
    with_active_theme(|theme| theme.id.clone())
}

/// A theme's colours and rules. Its provider outranks style.css, so a light
/// theme's `.composer` border and focus ring would come back on the floating
/// composers: they keep web's soft light shadow, focused or not.
pub(super) fn theme_css(doc: &caper_client::themes::ThemeDocument) -> String {
    ACTIVE_THEME.with(|theme| *theme.borrow_mut() = Rc::new(doc.clone()));
    let mut css = doc.to_gtk_css();
    if doc.is_light() {
        css.push_str(
            ".composer.floating,\n\
             .composer.floating:focus-within {\n\
               border-color: transparent;\n\
               box-shadow: 0 2px 8px rgba(15, 23, 42, 0.06);\n\
             }\n",
        );
    }
    css
}

const LEVELS: [NotificationLevel; 3] = [
    NotificationLevel::All,
    NotificationLevel::Mentions,
    NotificationLevel::Nothing,
];

/// Account settings kept in the app's state.
#[derive(Default)]
pub(super) struct AccountSettings {
    pub privacy: Option<String>,
    pub privacy_saving: bool,
    pub privacy_error: Option<String>,
    pub notifications: notifications::Notifications,
    /// What a failed save of the latest account notification change says
    /// under Do Not Disturb, when that change was Do Not Disturb or a status.
    pub pause_error: Option<&'static str>,
    pub blocks_error: Option<String>,
    /// Typing status as saved, `None` until it loads; a save in flight and
    /// why loading or saving failed. `typing_loaded` counts each new saved
    /// value, which resets the dialog's draft to it; `typing_notice` says
    /// "Saved." after a save.
    pub typing: Option<TypingStatus>,
    pub typing_saving: bool,
    pub typing_error: Option<String>,
    pub typing_loaded: u64,
    pub typing_notice: bool,
}

impl AccountSettings {
    /// A typing status loaded or saved: the dialog's draft follows it when
    /// it differs from the one shown.
    pub fn typing_saved(&mut self, status: TypingStatus) {
        if self.typing.as_ref() != Some(&status) {
            self.typing = Some(status);
            self.typing_loaded += 1;
        }
    }
}

/// What a failed Do Not Disturb change says.
const PAUSE_ERROR: &str = "Couldn’t save your changes. Try again.";
/// Under the choices Do Not Disturb overrides while it is on.
const DND_PAUSED: &str = "Paused while Do Not Disturb is on.";

/// What a failed save of `change` says under Do Not Disturb, if anything.
pub(super) fn pause_error(change: &Change) -> Option<&'static str> {
    match change {
        Change::Pause(_) => Some(PAUSE_ERROR),
        Change::Status { .. } => Some(STATUS_ERROR),
        _ => None,
    }
}

/// Do Not Disturb's end label ("Until 3:45 PM"), or `None` while it is off.
fn pause_label(notifications: &notifications::Notifications) -> Option<String> {
    notifications
        .paused(chrono::Utc::now())
        .map(|pause| notifications::pause_label(pause, &chrono::Local::now()))
}

/// The `pausedUntil` a Do Not Disturb preset sends now.
fn pause_change(preset: notifications::PausePreset) -> Change {
    Change::Pause(Some(notifications::pause_value(
        preset,
        &chrono::Local::now(),
    )))
}

pub(super) struct SettingsDialog {
    window: gtk::Window,
    stack: gtk::Stack,
    profile_avatar: AvatarView,
    profile_name: gtk::Label,
    profile_username: gtk::Label,
    obsidian_card: gtk::Button,
    paper_card: gtk::Button,
    startup_error: gtk::Label,
    voice_send: gtk::Switch,
    connection: gtk::Button,
    diagnostics: gtk::Button,
    dnd_switch: gtk::Switch,
    dnd_status: gtk::Label,
    dnd_preset_box: gtk::Box,
    dnd_presets: Vec<gtk::Button>,
    dnd_error: gtk::Label,
    /// "Paused while Do Not Disturb is on." under "Notify me about" and
    /// under the voice-start choice.
    dnd_paused: [gtk::Label; 2],
    levels: Vec<(NotificationLevel, gtk::CheckButton)>,
    voice_started: gtk::CheckButton,
    notifications_status: gtk::Label,
    privacy: Vec<(&'static str, gtk::CheckButton)>,
    privacy_status: gtk::Label,
    typing: Option<TypingSection>,
    blocked: gtk::Box,
    /// The blocked accounts the list shows, so it rebuilds only on change.
    blocked_shown: Option<Vec<String>>,
    /// The Updates section.
    pub(super) updates: super::updates::UpdatesRow,
}

/// Settings' Typing status: a live preview, the chosen emoji (each removes
/// itself when clicked) and Add emoji, the word that replaces "typing",
/// Save and Reset. The draft's emoji live here; its word is the entry's.
struct TypingSection {
    preview_emojis: gtk::Box,
    preview: gtk::Label,
    chips: gtk::Box,
    add: gtk::Button,
    verb: gtk::Entry,
    save: gtk::Button,
    reset: gtk::Button,
    status: gtk::Label,
    emojis: Vec<String>,
    /// The emoji the chips and preview show, so they rebuild on change.
    shown: Option<Vec<String>>,
    /// `AccountSettings::typing_loaded` the draft last took.
    loaded: u64,
}

fn theme_preset_card(id: &str, title: &str) -> gtk::Button {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let swatch = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    swatch.add_css_class("theme-swatch");
    swatch.add_css_class(&format!("theme-swatch-{id}"));
    swatch.set_height_request(54);

    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 4);
    sidebar.add_css_class("theme-swatch-sidebar");
    sidebar.set_width_request(44);
    for classes in [
        &["theme-swatch-bar", "brand"][..],
        &["theme-swatch-bar", "muted", "short"][..],
        &["theme-swatch-bar", "muted", "med"][..],
    ] {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        for class in classes {
            bar.add_css_class(class);
        }
        sidebar.append(&bar);
    }
    swatch.append(&sidebar);

    let canvas = gtk::Box::new(gtk::Orientation::Vertical, 4);
    canvas.add_css_class("theme-swatch-canvas");
    canvas.set_hexpand(true);
    let top_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    top_bar.add_css_class("theme-swatch-bar");
    top_bar.add_css_class("primary");
    canvas.append(&top_bar);
    let sub_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    sub_bar.add_css_class("theme-swatch-bar");
    sub_bar.add_css_class("muted");
    sub_bar.add_css_class("short");
    canvas.append(&sub_bar);
    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    canvas.append(&spacer);
    let pill = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    pill.add_css_class("theme-swatch-pill");
    pill.set_halign(gtk::Align::End);
    canvas.append(&pill);
    swatch.append(&canvas);
    card.append(&swatch);

    let meta = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let name = label(title, &["theme-card-name"]);
    name.set_hexpand(true);
    meta.append(&name);
    card.append(&meta);

    let button: gtk::Button = named("GtkButton", title);
    button.add_css_class("theme-card");
    button.set_hexpand(true);
    button.set_child(Some(&card));
    button
}

fn section(root: &gtk::Box, title: &str, first: bool) {
    if !first {
        let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
        rule.add_css_class("settings-rule");
        root.append(&rule);
    }
    let heading = label(title, &["settings-section"]);
    root.append(&heading);
}

use caper_client::voice::{OWN_ENGINE_DETAIL, OWN_ENGINE_TITLE};

/// A switch with its title and a quieter description, like the desktop's.
fn switch_row(root: &gtk::Box, title: &str, detail: &str) -> gtk::Switch {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 8);
    text.set_hexpand(true);
    text.append(&label(title, &["settings-label"]));
    let detail = label(detail, &["muted", "small"]);
    detail.set_wrap(true);
    text.append(&detail);
    row.append(&text);
    let switch = crate::app::named::<gtk::Switch>("GtkSwitch", title);
    switch.set_valign(gtk::Align::Center);
    row.append(&switch);
    root.append(&row);
    switch
}

fn status(label: &gtk::Label, text: Option<&str>, error: bool) {
    label.set_label(text.unwrap_or_default());
    label.set_visible(text.is_some());
    if error {
        label.add_css_class("error");
    } else {
        label.remove_css_class("error");
    }
}

impl App {
    pub(super) fn open_settings(self: &Rc<Self>) {
        self.open_settings_tab("account");
    }

    pub(super) fn open_settings_tab(self: &Rc<Self>, initial_tab: &str) {
        if let Some(dialog) = self.settings.borrow().as_ref() {
            if dialog.stack.child_by_name(initial_tab).is_some() {
                dialog.stack.set_visible_child_name(initial_tab);
            }
            dialog.window.present();
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            if !state.settings.privacy_saving {
                state.settings.privacy_error = None;
                self.account_op(&state, AccountOperation::LoadPrivacy);
            }
            state.settings.blocks_error = None;
            self.account_op(&state, AccountOperation::LoadBlocks);
            self.load_notifications(&mut state);
            if !state.settings.typing_saving && state.account.is_some() {
                // Shown at once from the account, then as loaded.
                if let Some(status) = state
                    .account
                    .as_ref()
                    .and_then(|account| account.typing_status.clone())
                {
                    state.settings.typing_saved(status);
                }
                state.settings.typing_error = None;
                state.settings.typing_notice = false;
                self.account_op(&state, AccountOperation::LoadTypingStatus);
            }
        }
        let window = gtk::Window::builder()
            .transient_for(&self.ui.window)
            .modal(true)
            .title("Settings")
            .default_width(760)
            .default_height(600)
            .build();
        window.add_css_class("caper");
        window.add_css_class("dialog");
        let signed_in = self.state.borrow().account.is_some();

        let shell = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        shell.add_css_class("settings-shell");
        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::None);
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        let sidebar_col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sidebar_col.add_css_class("settings-sidebar");
        sidebar_col.set_width_request(190);
        let sidebar_title = label("Settings", &["dialog-title", "settings-sidebar-title"]);
        sidebar_title.set_xalign(0.0);
        sidebar_col.append(&sidebar_title);
        let sidebar = gtk::StackSidebar::new();
        sidebar.set_stack(&stack);
        sidebar.set_vexpand(true);
        sidebar_col.append(&sidebar);
        if signed_in {
            let footer_rule = gtk::Separator::new(gtk::Orientation::Horizontal);
            footer_rule.add_css_class("settings-rule");
            sidebar_col.append(&footer_rule);
            let log_out = gtk::Button::new();
            log_out.add_css_class("flat");
            log_out.add_css_class("menu-item");
            let out_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            out_row.append(&self.images.icon_image(Icon::LogOut, "#b9bcbe", 15));
            let out_label = label("Log out", &[]);
            out_label.set_xalign(0.0);
            out_row.append(&out_label);
            log_out.set_child(Some(&out_row));
            let weak = Rc::downgrade(self);
            log_out.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.sign_out();
                }
            });
            sidebar_col.append(&log_out);
        }
        shell.append(&sidebar_col);
        shell.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        shell.append(&stack);

        let make_page = |name: &str, title: &str| {
            let page = gtk::Box::new(gtk::Orientation::Vertical, 10);
            page.add_css_class("dialog-body");
            let scroll = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .hexpand(true)
                .child(&page)
                .build();
            stack.add_titled(&scroll, Some(name), title);
            page
        };

        // Profile: your picture, name and @username, and Edit profile.
        let profile_avatar = AvatarView::new(48, false);
        let profile_name = label("", &["author"]);
        profile_name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let profile_username = label("", &["muted", "small"]);
        profile_username.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let typing = if signed_in {
            let account_page = make_page("account", "Account");
            section(&account_page, "Profile", true);
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.add_css_class("audio-panel");
            row.append(&profile_avatar.root);
            let names = gtk::Box::new(gtk::Orientation::Vertical, 2);
            names.set_hexpand(true);
            names.set_valign(gtk::Align::Center);
            names.append(&profile_name);
            names.append(&profile_username);
            row.append(&names);
            let edit = gtk::Button::with_label("Edit profile");
            edit.set_valign(gtk::Align::Center);
            let weak = Rc::downgrade(self);
            edit.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.open_profile_editor();
                }
            });
            row.append(&edit);
            account_page.append(&row);

            Some(self.typing_section(&account_page))
        } else {
            None
        };

        let appearance_page = make_page("appearance", "Appearance");
        section(&appearance_page, "Appearance", true);
        let theme_note = label(
            "Choose how Caper looks on this device.",
            &["muted", "small"],
        );
        theme_note.set_wrap(true);
        appearance_page.append(&theme_note);
        let preset_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        preset_row.set_homogeneous(true);
        let obsidian_card = theme_preset_card("obsidian", "Dark");
        let paper_card = theme_preset_card("paper", "Light");
        preset_row.append(&obsidian_card);
        preset_row.append(&paper_card);
        appearance_page.append(&preset_row);

        appearance_page.append(&label("Date format", &["settings-label", "settings-gap"]));
        let today = chrono::Local::now().date_naive();
        let chosen = self.date_format();
        let mut date_group: Option<gtk::CheckButton> = None;
        for format in DateFormat::ALL.into_iter().filter(|f| f.listed(chosen)) {
            let check = gtk::CheckButton::with_label(&format!(
                "{} \u{b7} {}",
                format.label(),
                format.example(today)
            ));
            check.set_group(date_group.as_ref());
            date_group.get_or_insert_with(|| check.clone());
            check.set_active(format == chosen);
            let weak = Rc::downgrade(self);
            check.connect_toggled(move |check| {
                if check.is_active()
                    && let Some(app) = weak.upgrade()
                {
                    app.apply_date_format(format);
                }
            });
            appearance_page.append(&check);
            if format == DateFormat::Auto {
                let note = label(
                    &format!(
                        "Using {} — follows your system locale.",
                        format.order().label()
                    ),
                    &["muted", "small"],
                );
                note.set_wrap(true);
                note.set_xalign(0.0);
                note.set_margin_start(28);
                appearance_page.append(&note);
            }
        }

        appearance_page.append(&label("Time format", &["settings-label", "settings-gap"]));
        let chosen = self.time_format();
        let mut time_group: Option<gtk::CheckButton> = None;
        for format in TimeFormat::ALL.into_iter().filter(|f| f.listed(chosen)) {
            let check = gtk::CheckButton::with_label(&format!(
                "{} \u{b7} {}",
                format.label(),
                format.example()
            ));
            check.set_group(time_group.as_ref());
            time_group.get_or_insert_with(|| check.clone());
            check.set_active(format == chosen);
            let weak = Rc::downgrade(self);
            check.connect_toggled(move |check| {
                if check.is_active()
                    && let Some(app) = weak.upgrade()
                {
                    app.apply_time_format(format);
                }
            });
            appearance_page.append(&check);
            if format == TimeFormat::Auto {
                let note = label(
                    &format!(
                        "Using {} — follows your system locale.",
                        format.clock().label()
                    ),
                    &["muted", "small"],
                );
                note.set_wrap(true);
                note.set_xalign(0.0);
                note.set_margin_start(28);
                appearance_page.append(&note);
            }
        }

        {
            let app = Rc::downgrade(self);
            obsidian_card.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.apply_theme_preset("obsidian");
                    app.render_settings();
                }
            });
        }
        {
            let app = Rc::downgrade(self);
            paper_card.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.apply_theme_preset("paper");
                    app.render_settings();
                }
            });
        }

        let mut levels = Vec::new();
        let mut privacy = Vec::new();
        let voice_started = gtk::CheckButton::with_label("When a voice call starts in a space");
        let notifications_status = label("", &["small"]);
        let privacy_status = label("", &["small"]);
        let blocked = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let dnd_switch: gtk::Switch = named("GtkSwitch", "Do Not Disturb");
        dnd_switch.set_valign(gtk::Align::Center);
        let dnd_status = label("", &["muted", "small"]);
        let dnd_preset_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let mut dnd_presets = Vec::new();
        let dnd_paused = [(); 2].map(|()| {
            let note = label(DND_PAUSED, &["muted", "small"]);
            note.set_xalign(0.0);
            note.set_wrap(true);
            note.set_visible(false);
            note
        });
        let dnd_error = label("", &["error", "small"]);
        if signed_in {
            let notif_page = make_page("notifications", "Notifications");
            section(&notif_page, "Notifications", true);
            // Do Not Disturb: bordered card matching Profile, Typing status, and Windows/Web.
            let dnd_card = gtk::Box::new(gtk::Orientation::Vertical, 10);
            dnd_card.add_css_class("audio-panel");
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let copy = gtk::Box::new(gtk::Orientation::Vertical, 2);
            copy.set_hexpand(true);
            let title = label("Do Not Disturb", &["settings-label"]);
            title.set_xalign(0.0);
            copy.append(&title);
            dnd_status.set_xalign(0.0);
            dnd_status.set_wrap(true);
            copy.append(&dnd_status);
            header.append(&copy);
            header.append(&dnd_switch);
            dnd_card.append(&header);
            for (title, preset) in PAUSE_PRESETS {
                if matches!(preset, notifications::PausePreset::Forever) {
                    continue;
                }
                let button = gtk::Button::with_label(title);
                let weak = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.change_notifications(Scope::Account, pause_change(preset));
                    }
                });
                dnd_preset_box.append(&button);
                dnd_presets.push(button);
            }
            dnd_card.append(&dnd_preset_box);
            let weak = Rc::downgrade(self);
            dnd_switch.connect_active_notify(move |switch| {
                if let Some(app) = weak.upgrade() {
                    let wanted = switch.is_active();
                    let current = pause_label(&app.state.borrow().settings.notifications).is_some();
                    if wanted != current {
                        let change = if wanted {
                            pause_change(notifications::PausePreset::Forever)
                        } else {
                            Change::Pause(None)
                        };
                        app.change_notifications(Scope::Account, change);
                    }
                }
            });
            dnd_error.set_wrap(true);
            dnd_card.append(&dnd_error);
            notif_page.append(&dnd_card);

            notif_page.append(&label(
                "Notify me about",
                &["settings-label", "settings-gap"],
            ));
            notif_page.append(&dnd_paused[0]);
            let mut group: Option<gtk::CheckButton> = None;
            for level in LEVELS {
                let check = gtk::CheckButton::with_label(notifications::account_level_label(level));
                check.set_group(group.as_ref());
                group.get_or_insert_with(|| check.clone());
                let weak = Rc::downgrade(self);
                check.connect_toggled(move |check| {
                    if check.is_active()
                        && let Some(app) = weak.upgrade()
                    {
                        app.change_notifications(Scope::Account, Change::Level(Some(level)));
                    }
                });
                notif_page.append(&check);
                levels.push((level, check));
            }
            let weak = Rc::downgrade(self);
            voice_started.connect_toggled(move |check| {
                if let Some(app) = weak.upgrade() {
                    let current = app
                        .state
                        .borrow()
                        .settings
                        .notifications
                        .account_voice_started();
                    if current != check.is_active() {
                        app.change_notifications(
                            Scope::Account,
                            Change::VoiceStarted(Some(check.is_active())),
                        );
                    }
                }
            });
            notif_page.append(&voice_started);
            dnd_paused[1].set_margin_start(28);
            notif_page.append(&dnd_paused[1]);
            notifications_status.set_wrap(true);
            notif_page.append(&notifications_status);
        }

        let voice_page = make_page("voice", "Voice & audio");
        section(&voice_page, "Voice & audio", true);
        let audio_panel = self.build_audio_panel(&window);
        voice_page.append(&audio_panel);
        let own_engine = switch_row(&voice_page, OWN_ENGINE_TITLE, OWN_ENGINE_DETAIL);
        own_engine.set_active(self.voice.borrow().preferences.own_media_engine);
        let weak = Rc::downgrade(self);
        own_engine.connect_active_notify(move |switch| {
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().preferences.own_media_engine = switch.is_active();
                app.save_voice();
            }
        });
        let voice_rule = gtk::Separator::new(gtk::Orientation::Horizontal);
        voice_rule.add_css_class("settings-rule");
        voice_page.append(&voice_rule);
        let voice_send = switch_row(
            &voice_page,
            "Send voice messages immediately",
            "Send as soon as you stop recording. When off, recordings stay in the composer so you can review them first.",
        );
        voice_send.set_active(self.voice_send_on_stop());
        let audio_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        audio_buttons.add_css_class("settings-gap");
        let connection = gtk::Button::with_label("Connection details");
        let diagnostics = gtk::Button::with_label("Audio diagnostics");
        for (button, is_connection) in [(&connection, true), (&diagnostics, false)] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.open_report(is_connection);
                }
            });
            audio_buttons.append(button);
        }
        voice_page.append(&audio_buttons);

        if signed_in {
            let privacy_page = make_page("privacy", "Privacy");
            section(&privacy_page, "Privacy & blocked accounts", true);
            privacy_page.append(&label("Who can message you", &["settings-label"]));
            let mut group: Option<gtk::CheckButton> = None;
            for (value, title, detail) in DM_PRIVACY {
                let check = gtk::CheckButton::with_label(title);
                check.set_group(group.as_ref());
                group.get_or_insert_with(|| check.clone());
                let weak = Rc::downgrade(self);
                check.connect_toggled(move |check| {
                    if check.is_active()
                        && let Some(app) = weak.upgrade()
                    {
                        app.save_privacy(value);
                    }
                });
                privacy_page.append(&check);
                if let Some(detail) = detail {
                    let detail = label(detail, &["muted", "small", "radio-detail"]);
                    detail.set_wrap(true);
                    privacy_page.append(&detail);
                }
                privacy.push((value, check));
            }
            privacy_status.set_wrap(true);
            privacy_page.append(&privacy_status);
            privacy_page.append(&label(
                "Blocked accounts",
                &["settings-label", "settings-gap"],
            ));
            privacy_page.append(&blocked);
            let delete: gtk::LinkButton = named("GtkLinkButton", "Delete account");
            delete.set_uri(DELETE_ACCOUNT_URL);
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            content.append(&label("Delete account", &[]));
            content.append(&self.images.icon_image(Icon::ExternalLink, "#e5735a", 12));
            delete.set_child(Some(&content));
            delete.add_css_class("danger-link");
            delete.set_halign(gtk::Align::Start);
            privacy_page.append(&delete);
        }

        let system_page = make_page("system", "System");
        section(&system_page, "System", true);
        let startup = switch_row(
            &system_page,
            "Launch at login",
            "Automatically open Caper when you sign in to your computer.",
        );
        let startup_error = label("", &["error", "small"]);
        startup_error.set_wrap(true);
        system_page.append(&startup_error);
        match caper_client::startup::enabled() {
            Ok(enabled) => {
                startup.set_active(enabled);
                status(&startup_error, None, false);
            }
            Err(error) => status(
                &startup_error,
                Some(&format!("Could not read startup settings: {error}")),
                true,
            ),
        }

        let keep_running = switch_row(
            &system_page,
            caper_client::background::SETTING_TITLE,
            caper_client::background::SETTING_DETAIL,
        );
        keep_running.set_active(self.keep_running());
        if let Some(row) = keep_running.parent() {
            row.set_margin_top(8);
        }
        let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
        rule.add_css_class("settings-rule");
        system_page.append(&rule);
        let quit = gtk::Button::with_label("Quit Caper");
        quit.set_halign(gtk::Align::Start);
        let weak = Rc::downgrade(self);
        quit.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.quit_app();
            }
        });
        system_page.append(&quit);

        let about_page = make_page("about", "About");
        let updates = self.updates_section(&about_page);

        let weak = Rc::downgrade(self);
        startup.connect_state_set(move |switch, requested| {
            let Some(app) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let result = caper_client::startup::set_enabled(requested);
            if let Some(dialog) = app.settings.borrow().as_ref() {
                match &result {
                    Ok(()) => status(&dialog.startup_error, None, false),
                    Err(error) => status(
                        &dialog.startup_error,
                        Some(&format!("Could not change startup settings: {error}")),
                        true,
                    ),
                }
            }
            if result.is_err() {
                // Stay where the system is.
                switch.set_state(!requested);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        let weak = Rc::downgrade(self);
        keep_running.connect_active_notify(move |switch| {
            if let Some(app) = weak.upgrade() {
                app.set_keep_running(switch.is_active());
            }
        });
        let weak = Rc::downgrade(self);
        voice_send.connect_active_notify(move |switch| {
            if let Some(app) = weak.upgrade() {
                app.set_voice_send_on_stop(switch.is_active());
                app.render();
            }
        });

        let weak = Rc::downgrade(self);
        stack.connect_visible_child_name_notify(move |stack| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if stack.visible_child_name().as_deref() == Some("voice") {
                app.voice.borrow_mut().refresh_devices();
                app.render_audio();
            } else {
                app.stop_audio_tests();
            }
        });
        if stack.child_by_name(initial_tab).is_some() {
            stack.set_visible_child_name(initial_tab);
            if initial_tab == "voice" {
                self.voice.borrow_mut().refresh_devices();
            }
        }

        window.set_child(Some(&shell));
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.close_audio();
                app.settings.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        let keys = gtk::EventControllerKey::new();
        let weak = window.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape
                && let Some(window) = weak.upgrade()
            {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        *self.settings.borrow_mut() = Some(SettingsDialog {
            window: window.clone(),
            stack,
            profile_avatar,
            profile_name,
            profile_username,
            obsidian_card,
            paper_card,
            startup_error,
            voice_send,
            connection,
            diagnostics,
            dnd_switch,
            dnd_status,
            dnd_preset_box,
            dnd_presets,
            dnd_paused,
            dnd_error,
            levels,
            voice_started,
            notifications_status,
            privacy,
            privacy_status,
            typing,
            blocked,
            blocked_shown: None,
            updates,
        });
        self.render_settings();
        self.render_updates();
        window.present();
    }

    pub(super) fn close_settings(&self) {
        self.close_audio();
        let dialog = self.settings.borrow_mut().take();
        if let Some(dialog) = dialog {
            dialog.window.destroy();
        }
    }

    pub(super) fn current_theme(&self) -> caper_client::themes::ThemeDocument {
        let parsed = self
            .prefs
            .get::<String>(caper_client::themes::THEME_PREF_KEY)
            .and_then(|raw| caper_client::themes::parse_theme_preference(&raw).ok());
        match parsed {
            Some(doc) if doc.id == "paper" || doc.is_light() => caper_client::themes::paper(),
            _ => caper_client::themes::obsidian(),
        }
    }

    /// This device's date format.
    fn date_format(&self) -> DateFormat {
        DateFormat::from_value(&self.prefs.get::<String>(dates::KEY).unwrap_or_default())
    }

    /// Saves and applies a date format; open messages, schedules, DND and inbox update.
    fn apply_date_format(self: &Rc<Self>, format: DateFormat) {
        self.prefs.set(dates::KEY, format.value());
        dates::set(format);
        self.render();
        self.render_inbox();
        self.render_settings();
    }

    /// This device's time format.
    fn time_format(&self) -> TimeFormat {
        TimeFormat::from_value(
            &self
                .prefs
                .get::<String>(dates::TIME_KEY)
                .unwrap_or_default(),
        )
    }

    /// Saves and applies a time format; open messages, schedules, DND and inbox update.
    fn apply_time_format(self: &Rc<Self>, format: TimeFormat) {
        self.prefs.set(dates::TIME_KEY, format.value());
        dates::set_time(format);
        self.render();
        self.render_inbox();
        self.render_settings();
    }

    pub(super) fn apply_theme_preset(self: &Rc<Self>, id: &str) {
        let doc = if id == "paper" {
            caper_client::themes::paper()
        } else {
            caper_client::themes::obsidian()
        };
        self.prefs
            .set(caper_client::themes::THEME_PREF_KEY, doc.id.clone());
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_application_prefer_dark_theme(!doc.is_light());
        }
        self.theme_style.load_from_data(&theme_css(&doc));
        self.ui
            .rail_glow
            .set_sidebar(crate::glow::rgb(&doc.surfaces.sidebar));
        self.ui.composer.rich.apply_theme();
        self.ui.thread_composer.rich.apply_theme();
        for popup in self.suggestions.borrow().iter() {
            popup.apply_theme();
        }
        self.render_rows();
    }

    pub(super) fn load_notifications(&self, state: &mut State) {
        if state.token.is_some()
            && let Some(revision) = state.settings.notifications.start_load()
        {
            self.account_op(state, AccountOperation::LoadNotifications { revision });
        }
    }

    /// Applies a choice at once and saves it; a failed save reverts with
    /// an inline error.
    pub(super) fn change_notifications(self: &Rc<Self>, scope: Scope, change: Change) {
        {
            // Render mirrors saved values into the buttons, which toggles
            // them while the state is borrowed: nothing to save then.
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            let unchanged = matches!(
                (&scope, &change),
                (Scope::Account, Change::Level(Some(level)))
                    if state.settings.notifications.account_level() == Some(*level)
            );
            if unchanged || state.token.is_none() {
                drop(state);
                self.render_settings();
                return;
            }
            // False also while this scope saves: the change shows now and
            // is sent once that save settles.
            if state.settings.notifications.begin(&scope, &change) {
                if scope == Scope::Account {
                    state.settings.pause_error = pause_error(&change);
                }
                self.account_op(
                    &state,
                    AccountOperation::SaveNotifications { scope, change },
                );
            }
            // The account bar shows Do Not Disturb, rows their mutes, and
            // your member row your status.
            state.layout += 1;
        }
        self.render_layout();
        self.render_members();
        self.render_settings();
    }

    /// The window a dialog opened now sits over: Settings while it is
    /// open (Edit profile, Audio test, What's new), else the main window.
    pub(super) fn dialog_parent(&self) -> gtk::Window {
        self.settings
            .try_borrow()
            .ok()
            .and_then(|dialog| dialog.as_ref().map(|dialog| dialog.window.clone()))
            .unwrap_or_else(|| self.ui.window.clone().upcast())
    }

    /// The account bar's Profile & Status popover: a "Status" heading over
    /// Online, Idle and Invisible; separator; Do Not Disturb (its durations
    /// folded under it), the current one checked; separator; "Edit profile…".
    pub(super) fn dnd_menu(self: &Rc<Self>, anchor: &gtk::Button) {
        let (current, paused, ready, error) = {
            let mut state = self.state.borrow_mut();
            if !state.settings.notifications.ready() {
                self.load_notifications(&mut state);
            }
            let notifications = &state.settings.notifications;
            (
                notifications.status(chrono::Utc::now()),
                pause_label(notifications),
                notifications.ready(),
                state
                    .settings
                    .pause_error
                    .filter(|_| notifications.error(&Scope::Account).is_some()),
            )
        };
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        let items = gtk::Box::new(gtk::Orientation::Vertical, 2);
        items.add_css_class("profile-menu");
        let heading = label("Status", &["muted", "small"]);
        heading.set_xalign(0.0);
        heading.set_margin_start(10);
        heading.set_margin_end(10);
        heading.set_margin_top(6);
        heading.set_margin_bottom(2);
        items.append(&heading);
        // A choice saves at once and closes the menu.
        let choose = |button: &gtk::Button,
                      status: Status,
                      preset: Option<notifications::PausePreset>| {
            let (weak, menu) = (Rc::downgrade(self), popover.clone());
            button.connect_clicked(move |_| {
                menu.popdown();
                if let Some(app) = weak.upgrade() {
                    // A preset's time counts from the click.
                    let until = preset
                        .map(|preset| notifications::pause_value(preset, &chrono::Local::now()));
                    app.change_notifications(Scope::Account, Change::status(status, until));
                }
            });
        };
        for status in Status::ALL {
            let detail = match status {
                Status::DoNotDisturb => Some(
                    paused
                        .clone()
                        .filter(|_| current == status)
                        .unwrap_or_else(|| "Pause notifications".into()),
                ),
                Status::Invisible => Some("Appear offline".to_owned()),
                _ => None,
            };
            let row = gtk::Button::new();
            row.add_css_class("flat");
            row.add_css_class("menu-item");
            row.set_sensitive(ready);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            // The mark others see on your avatar: a dot, or the moon.
            let mark: gtk::Widget = match status {
                Status::DoNotDisturb => self.images.icon_image(Icon::Moon, "#b9bcbe", 15).upcast(),
                status => {
                    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    dot.set_css_classes(&[
                        "status-mark",
                        match status {
                            Status::Online => "online",
                            Status::Idle => "idle",
                            _ => "offline",
                        },
                    ]);
                    dot.set_valign(gtk::Align::Center);
                    dot.upcast()
                }
            };
            line.append(&mark);
            let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
            text.set_hexpand(true);
            text.set_valign(gtk::Align::Center);
            let name = label(status.label(), &[]);
            name.set_xalign(0.0);
            text.append(&name);
            if let Some(detail) = &detail {
                let second = label(detail, &["muted", "small"]);
                second.set_xalign(0.0);
                text.append(&second);
            }
            line.append(&text);
            if status == current {
                line.append(&self.images.icon_image(Icon::Check, "#b9bcbe", 14));
            }
            if status == Status::DoNotDisturb {
                line.append(&self.images.icon_image(Icon::ChevronRight, "#b9bcbe", 14));
            }
            row.set_child(Some(&line));
            // Named by its label, described by its second line; the check
            // mark is its checked state.
            let mut accessibility = format!(
                "<property name=\"label\">{}</property><state name=\"checked\">{}</state>",
                glib::markup_escape_text(status.label()),
                status == current,
            );
            if let Some(detail) = &detail {
                accessibility.push_str(&format!(
                    "<property name=\"description\">{}</property>",
                    glib::markup_escape_text(detail),
                ));
            }
            super::apply_accessibility(row.upcast_ref(), &accessibility);
            // What others see comes first; pausing notifications after.
            if status == Status::DoNotDisturb {
                items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            items.append(&row);
            if status != Status::DoNotDisturb {
                choose(&row, status, None);
                continue;
            }
            // Durations stay folded under it, like a space's Mute space.
            crate::app::set_expanded(row.upcast_ref(), false);
            let choices = gtk::Box::new(gtk::Orientation::Vertical, 2);
            choices.set_margin_start(23);
            choices.set_visible(false);
            for (text, preset) in PAUSE_PRESETS {
                let button = gtk::Button::with_label(text);
                button.add_css_class("flat");
                button.add_css_class("menu-item");
                button.set_sensitive(ready);
                if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                    label.set_xalign(0.0);
                }
                choose(&button, Status::DoNotDisturb, Some(preset));
                choices.append(&button);
            }
            items.append(&choices);
            row.connect_clicked(move |row| {
                let open = !choices.is_visible();
                choices.set_visible(open);
                crate::app::set_expanded(row.upcast_ref(), open);
            });
        }
        if let Some(error) = error {
            let line = label(error, &["error", "small"]);
            line.set_wrap(true);
            line.set_max_width_chars(28);
            line.set_xalign(0.0);
            line.set_margin_start(12);
            line.set_margin_end(12);
            line.set_margin_bottom(6);
            items.append(&line);
        }
        items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let edit = gtk::Button::new();
        edit.add_css_class("flat");
        edit.add_css_class("menu-item");
        let edit_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        edit_line.append(&self.images.icon_image(Icon::User, "#b9bcbe", 15));
        let edit_label = label("Edit profile…", &[]);
        edit_label.set_xalign(0.0);
        edit_label.set_hexpand(true);
        edit_line.append(&edit_label);
        edit.set_child(Some(&edit_line));
        let (weak, menu) = (Rc::downgrade(self), popover.clone());
        edit.connect_clicked(move |_| {
            menu.popdown();
            if let Some(app) = weak.upgrade() {
                app.open_profile_editor();
            }
        });
        items.append(&edit);
        popover.set_child(Some(&items));
        super::popup(&popover, anchor.upcast_ref());
    }

    /// The Typing status section, under Profile, inside a bordered card matching Profile and Do Not Disturb.
    fn typing_section(self: &Rc<Self>, root: &gtk::Box) -> TypingSection {
        section(root, "Typing status", false);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
        card.add_css_class("audio-panel");
        let hint = label(
            "Add up to 3 emoji or replace “typing” with your own word.",
            &["muted", "small"],
        );
        hint.set_wrap(true);
        card.append(&hint);
        let preview_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        preview_row.add_css_class("typing-status-preview");
        let preview_emojis = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        preview_emojis.add_css_class("typing-emojis");
        preview_emojis.set_valign(gtk::Align::Center);
        let preview = label("", &["typing"]);
        preview.set_ellipsize(gtk::pango::EllipsizeMode::End);
        preview_row.append(&preview_emojis);
        preview_row.append(&preview);
        card.append(&preview_row);

        card.append(&label(
            &format!("Emoji (up to {})", typing_status::EMOJI_MAX),
            &["settings-label"],
        ));
        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let add: gtk::Button = named("GtkButton", "Add a typing emoji");
        add.set_child(Some(&self.images.icon_image(
            Icon::SmilePlus,
            "#b9bcbe",
            18,
        )));
        add.add_css_class("typing-status-chip");
        add.set_tooltip_text(Some("Add a typing emoji"));
        let weak = Rc::downgrade(self);
        add.connect_clicked(move |button| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let picked = Rc::downgrade(&app);
            crate::picker::show(
                &app.images,
                button.upcast_ref(),
                "Choose emoji",
                Default::default(),
                None,
                move |emoji, _| {
                    let Some(app) = picked.upgrade() else {
                        return;
                    };
                    if let Some(typing) = app
                        .settings
                        .borrow_mut()
                        .as_mut()
                        .and_then(|dialog| dialog.typing.as_mut())
                        && typing.emojis.len() < typing_status::EMOJI_MAX
                    {
                        typing.emojis.push(emoji);
                    }
                    app.render_settings();
                },
            );
        });
        let chip_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        chip_row.append(&chips);
        chip_row.append(&add);
        card.append(&chip_row);

        card.append(&label("Custom word", &["settings-label"]));
        let verb: gtk::Entry = named("GtkEntry", "Custom word");
        verb.set_placeholder_text(Some("typing"));
        verb.set_max_length(typing_status::VERB_MAX as i32);
        let weak = Rc::downgrade(self);
        verb.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.render_settings();
            }
        });
        card.append(&verb);

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let save = gtk::Button::with_label("Save");
        save.add_css_class("primary");
        let weak = Rc::downgrade(self);
        save.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let draft = app
                .settings
                .borrow()
                .as_ref()
                .and_then(|dialog| dialog.typing.as_ref())
                .map(|typing| typing_status::draft(&typing.emojis, &typing.verb.text()));
            if let Some(draft) = draft {
                app.save_typing_status(draft);
            }
        });
        let reset = gtk::Button::with_label("Reset");
        let weak = Rc::downgrade(self);
        reset.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.save_typing_status(TypingStatus::default());
            }
        });
        let status = label("", &["small"]);
        status.set_wrap(true);
        status.set_valign(gtk::Align::Center);
        actions.append(&save);
        actions.append(&reset);
        actions.append(&status);
        card.append(&actions);
        root.append(&card);
        TypingSection {
            preview_emojis,
            preview,
            chips,
            add,
            verb,
            save,
            reset,
            status,
            emojis: Vec::new(),
            shown: None,
            loaded: 0,
        }
    }

    fn save_typing_status(self: &Rc<Self>, status: TypingStatus) {
        {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            let settings = &mut state.settings;
            if settings.typing_saving || settings.typing.is_none() {
                return;
            }
            settings.typing_saving = true;
            settings.typing_error = None;
            settings.typing_notice = false;
            self.account_op(&state, AccountOperation::SaveTypingStatus(status));
        }
        self.render_settings();
    }

    /// The Typing status section as the account and draft have it.
    fn render_typing_status(self: &Rc<Self>, typing: &mut TypingSection, state: &State) {
        let settings = &state.settings;
        if typing.loaded != settings.typing_loaded {
            typing.loaded = settings.typing_loaded;
            let saved = settings.typing.clone().unwrap_or_default();
            typing.emojis = saved.emojis;
            let verb = saved.verb.unwrap_or_default();
            if typing.verb.text() != verb {
                typing.verb.set_text(&verb);
            }
        }
        let editable = settings.typing.is_some() && !settings.typing_saving;
        let draft = typing_status::draft(&typing.emojis, &typing.verb.text());
        let shown = typing_status::indicator(&[(state.name().as_str(), Some(&draft))]);
        typing.preview.set_label(&shown.label);
        if typing.shown.as_ref() != Some(&typing.emojis) {
            for parent in [&typing.chips, &typing.preview_emojis] {
                while let Some(child) = parent.first_child() {
                    parent.remove(&child);
                }
            }
            for emoji in &shown.emojis {
                typing
                    .preview_emojis
                    .append(&match caper_client::emoji::find(emoji) {
                        Some(entry) => self.images.emoji_image(entry, 16).upcast::<gtk::Widget>(),
                        None => label(emoji, &[]).upcast(),
                    });
            }
            for (index, emoji) in typing.emojis.iter().enumerate() {
                let chip: gtk::Button = named("GtkButton", &format!("Remove {emoji}"));
                chip.add_css_class("typing-status-chip");
                chip.set_tooltip_text(Some("Remove"));
                match caper_client::emoji::find(emoji) {
                    Some(entry) => chip.set_child(Some(&self.images.emoji_image(entry, 20))),
                    None => chip.set_label(emoji),
                }
                let weak = Rc::downgrade(self);
                chip.connect_clicked(move |_| {
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    if let Some(typing) = app
                        .settings
                        .borrow_mut()
                        .as_mut()
                        .and_then(|dialog| dialog.typing.as_mut())
                        && index < typing.emojis.len()
                    {
                        typing.emojis.remove(index);
                    }
                    app.render_settings();
                });
                typing.chips.append(&chip);
            }
            typing.shown = Some(typing.emojis.clone());
        }
        typing.preview_emojis.set_visible(!shown.emojis.is_empty());
        let mut child = typing.chips.first_child();
        while let Some(chip) = child {
            chip.set_sensitive(editable);
            child = chip.next_sibling();
        }
        typing
            .add
            .set_visible(typing.emojis.len() < typing_status::EMOJI_MAX);
        typing.add.set_sensitive(editable);
        typing.verb.set_sensitive(editable);
        let changed = typing_status::changed(settings.typing.as_ref(), &draft);
        typing.save.set_label(if settings.typing_saving {
            "Saving…"
        } else {
            "Save"
        });
        typing
            .save
            .set_sensitive(changed && !settings.typing_saving);
        typing
            .reset
            .set_visible(typing_status::resettable(settings.typing.as_ref()));
        typing.reset.set_sensitive(!settings.typing_saving);
        let (text, error) = match &settings.typing_error {
            Some(error) => (Some(error.clone()), true),
            None if settings.typing.is_none() => (Some("Loading…".to_owned()), false),
            None if settings.typing_notice && !changed => (Some("Saved.".to_owned()), false),
            None => (None, false),
        };
        status(&typing.status, text.as_deref(), error);
    }

    fn save_privacy(self: &Rc<Self>, value: &str) {
        {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            let settings = &mut state.settings;
            if settings.privacy_saving || settings.privacy.as_deref() == Some(value) {
                drop(state);
                self.render_settings();
                return;
            }
            let previous = settings.privacy.replace(value.to_owned());
            settings.privacy_saving = true;
            settings.privacy_error = None;
            self.account_op(
                &state,
                AccountOperation::SavePrivacy {
                    value: value.to_owned(),
                    previous,
                },
            );
        }
        self.render_settings();
    }

    pub(super) fn render_settings(self: &Rc<Self>) {
        let Ok(mut dialog) = self.settings.try_borrow_mut() else {
            return;
        };
        let Some(dialog) = dialog.as_mut() else {
            return;
        };
        let Ok(state) = self.state.try_borrow() else {
            return;
        };
        let settings = &state.settings;
        let is_paper = self.current_theme().id == "paper";
        if is_paper {
            dialog.obsidian_card.remove_css_class("selected");
            dialog.paper_card.add_css_class("selected");
        } else {
            dialog.obsidian_card.add_css_class("selected");
            dialog.paper_card.remove_css_class("selected");
        }
        if let Some(account) = &state.account {
            let name = state.name();
            dialog.profile_avatar.set(
                &self.images,
                &Avatar::new(
                    &name,
                    account.avatar_id,
                    &account.avatar_asset,
                    &account.avatar_url,
                ),
            );
            dialog.profile_name.set_label(&name);
            dialog.profile_username.set_label(
                &account
                    .username
                    .as_ref()
                    .map(|username| format!("@{username}"))
                    .unwrap_or_default(),
            );
        }
        dialog.voice_send.set_active(self.voice_send_on_stop());
        dialog.connection.set_visible(
            self.voice
                .try_borrow()
                .is_ok_and(|voice| voice.connection_details_available()),
        );
        dialog.diagnostics.set_visible(
            state
                .account
                .as_ref()
                .is_some_and(|account| account.debug_enabled)
                && self.voice.try_borrow().is_ok_and(|voice| {
                    voice.connection_details_available()
                        || voice.audio_processing_report().is_some()
                }),
        );
        // Notifications: only enabled once loaded.
        let level = settings.notifications.account_level();
        // Not greyed out while saving: a change made then waits its turn
        // (`Notifications::begin`), and greying the group out flashes it.
        let account_error = settings.notifications.error(&Scope::Account);
        // Do Not Disturb.
        let paused = pause_label(&settings.notifications);
        dialog.dnd_switch.set_sensitive(level.is_some());
        if dialog.dnd_switch.is_active() != paused.is_some() {
            dialog.dnd_switch.set_active(paused.is_some());
        }
        dialog.dnd_status.set_label(&paused.as_ref().map_or_else(
            || {
                "Pause notifications across all your devices. Unread counts still update."
                    .to_owned()
            },
            |until| format!("On · {until}"),
        ));
        dialog.dnd_preset_box.set_visible(paused.is_none());
        for button in &dialog.dnd_presets {
            button.set_sensitive(level.is_some());
        }
        for note in &dialog.dnd_paused {
            note.set_visible(paused.is_some());
        }
        let pause_error = settings.pause_error.filter(|_| account_error.is_some());
        status(&dialog.dnd_error, pause_error, true);
        for (choice, check) in &dialog.levels {
            check.set_sensitive(level.is_some());
            if level == Some(*choice) && !check.is_active() {
                check.set_active(true);
            }
        }
        dialog.voice_started.set_sensitive(level.is_some());
        let voice = settings.notifications.account_voice_started();
        if dialog.voice_started.is_active() != voice {
            dialog.voice_started.set_active(voice);
        }
        let (text, error) = if let Some(error) = account_error.filter(|_| pause_error.is_none()) {
            (Some(error.to_owned()), true)
        } else if level.is_none() {
            match settings.notifications.load_error() {
                Some(error) => (Some(error.to_owned()), true),
                None => (Some("Loading…".to_owned()), false),
            }
        } else {
            (None, false)
        };
        status(&dialog.notifications_status, text.as_deref(), error);
        if let Some(typing) = dialog.typing.as_mut() {
            self.render_typing_status(typing, &state);
        }
        // Privacy.
        let loaded = settings.privacy.is_some();
        for (value, check) in &dialog.privacy {
            check.set_sensitive(loaded);
            if settings.privacy.as_deref() == Some(*value) && !check.is_active() {
                check.set_active(true);
            }
        }
        let (text, error) = match &settings.privacy_error {
            Some(error) => (Some(error.clone()), true),
            None if !loaded => (Some("Loading…".to_owned()), false),
            None => (None, false),
        };
        status(&dialog.privacy_status, text.as_deref(), error);
        // Blocked accounts, rebuilt only when the list changes.
        let ids = state
            .blocks
            .as_ref()
            .map(|blocks| blocks.iter().map(|block| block.id.clone()).collect());
        let shown = (ids.clone(), settings.blocks_error.clone(), state.block_busy);
        if dialog.blocked_shown.as_ref() != shown.0.as_ref()
            || shown.1.is_some()
            || dialog.blocked.first_child().is_none()
        {
            while let Some(child) = dialog.blocked.first_child() {
                dialog.blocked.remove(&child);
            }
            match &state.blocks {
                None if shown.1.is_none() => {
                    dialog
                        .blocked
                        .append(&label("Loading…", &["muted", "small"]));
                }
                None => {}
                Some(blocks) if blocks.is_empty() => {
                    dialog
                        .blocked
                        .append(&label("You haven’t blocked anyone.", &["muted", "small"]));
                }
                Some(blocks) => {
                    for account in blocks {
                        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                        row.add_css_class("blocked-account");
                        let view = crate::images::AvatarView::new(28, false);
                        view.set(
                            &self.images,
                            &crate::images::Avatar::new(
                                &account.display_name,
                                account.avatar_id,
                                &account.avatar_asset,
                                &account.avatar_url,
                            ),
                        );
                        row.append(&view.root);
                        let names = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        names.set_hexpand(true);
                        names.append(&label(&account.display_name, &["field"]));
                        names.append(&label(
                            &format!("@{}", account.username),
                            &["muted", "small"],
                        ));
                        row.append(&names);
                        let unblock = gtk::Button::with_label("Unblock");
                        unblock.set_valign(gtk::Align::Center);
                        let (weak, account) = (Rc::downgrade(self), account.clone());
                        unblock.connect_clicked(move |_| {
                            if let Some(app) = weak.upgrade() {
                                app.set_block(account.clone(), false, None);
                            }
                        });
                        row.append(&unblock);
                        dialog.blocked.append(&row);
                    }
                }
            }
            if let Some(error) = &shown.1 {
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                line.append(&label(error, &["error", "small"]));
                let retry = gtk::Button::with_label("Try again");
                retry.add_css_class("flat");
                retry.add_css_class("inline");
                let weak = Rc::downgrade(self);
                retry.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        {
                            let mut state = app.state.borrow_mut();
                            state.settings.blocks_error = None;
                            app.account_op(&state, AccountOperation::LoadBlocks);
                        }
                        app.render_settings();
                    }
                });
                line.append(&retry);
                dialog.blocked.append(&line);
            }
            dialog.blocked_shown = ids;
        }
        for row in std::iter::successors(dialog.blocked.first_child(), |row| row.next_sibling()) {
            if let Some(button) = row.last_child().and_downcast::<gtk::Button>() {
                button.set_sensitive(!state.block_busy);
            }
        }
    }
}
