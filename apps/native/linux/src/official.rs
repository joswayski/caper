//! The official Caper space (web's `OfficialSpace.tsx`): its Official badge,
//! and the one-time offer to join it after the spaces list loads. Join space
//! or Not now answers the offer on every device; closing the window without
//! either asks again next launch. A child of `app`.

use super::admin::{actions, button, hint};
use super::{App, State};
use crate::images::{Avatar, AvatarView, Icon, Images};
use crate::ui::label;
use caper_client::model::{OfficialSpace, Space};
use caper_client::worker::{AccountOperation, AccountResult};
use gtk::prelude::*;
use std::rc::Rc;

/// The badge's botanical accent (`accent.bright`).
pub(super) const ACCENT: &str = "#77a659";

pub(super) const BODY: &str = "Give feedback, ask for help and see what’s new. The Caper team is there, so if anything trips you up while you’re getting set up, just ask.";

/// The offer: what the server offered (waiting to show, or showing), the
/// answer in flight (`Some(true)` joining), why the last answer failed, and
/// once joined beside other spaces, the notice that replaces it.
#[derive(Default)]
pub(super) struct Offer {
    offer: Option<OfficialSpace>,
    pending: Option<bool>,
    error: Option<String>,
    joined: Option<String>,
}

pub(super) struct OfficialWindow {
    pub(super) window: gtk::Window,
    answers: gtk::Box,
    join: gtk::Button,
    dismiss: gtk::Button,
    error: gtk::Label,
    notice: gtk::Box,
    notice_text: gtk::Label,
}

/// The "Official" pill (the invite preview and the offer).
pub(super) fn pill(images: &Images) -> gtk::Box {
    let pill = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    pill.add_css_class("official-badge");
    pill.set_valign(gtk::Align::Center);
    pill.set_tooltip_text(Some("Official Caper space"));
    pill.append(&images.icon_image(Icon::BadgeCheck, ACCENT, 13));
    pill.append(&label("Official", &[]));
    pill
}

impl App {
    /// `GET /api/official-space`, once the spaces list is in. Best effort:
    /// a failure shows nothing.
    pub(super) fn check_official_space(&self, state: &State) {
        self.account_op(state, AccountOperation::LoadOfficialSpace);
    }

    pub(super) fn official_result(&self, state: &mut State, result: AccountResult) {
        let offer = &mut state.official;
        match result {
            AccountResult::OfficialSpace(Ok(official)) => {
                if official.offer && official.space.is_some() && offer.offer.is_none() {
                    *offer = Offer {
                        offer: Some(official),
                        ..Offer::default()
                    };
                }
            }
            AccountResult::OfficialSpaceJoined(Ok(joined)) => {
                offer.pending = None;
                offer.error = None;
                let space = joined.space;
                // An account already in a space (one an invite brought it
                // to, say) stays where it is.
                let elsewhere = state.spaces.iter().any(|item| item.id != space.id);
                match state.spaces.iter_mut().find(|item| item.id == space.id) {
                    Some(existing) => *existing = space.clone(),
                    None => state.spaces.push(space.clone()),
                }
                if elsewhere {
                    state.official.joined = Some(format!(
                        "You joined {}. Find it in your spaces.",
                        space.name
                    ));
                } else {
                    state.official = Offer::default();
                    self.navigate(state, Some(space.id), joined.channel_id);
                }
            }
            AccountResult::OfficialSpaceDismissed(Ok(())) => *offer = Offer::default(),
            AccountResult::OfficialSpaceJoined(Err(error))
            | AccountResult::OfficialSpaceDismissed(Err(error)) => {
                offer.pending = None;
                offer.error = Some(error);
            }
            _ => {}
        }
    }

    /// Opens, updates or closes the offer to match `State::official`. It
    /// waits while the profile editor (first sign-in) is open.
    pub(super) fn render_official(self: &Rc<Self>) {
        let showing = {
            let Ok(state) = self.state.try_borrow() else {
                return;
            };
            state.official.offer.is_some()
        };
        if !showing {
            if let Some(window) = self.official_window.borrow_mut().take() {
                window.window.destroy();
            }
            return;
        }
        if self.official_window.borrow().is_none() {
            if self.profile_dialog.borrow().is_some() || self.state.borrow().profile_setup {
                return;
            }
            let Some(window) = self.build_official() else {
                return;
            };
            window.window.present();
            window.join.grab_focus();
            *self.official_window.borrow_mut() = Some(window);
        }
        let Ok(widgets) = self.official_window.try_borrow() else {
            return;
        };
        let (Some(widgets), Ok(state)) = (widgets.as_ref(), self.state.try_borrow()) else {
            return;
        };
        let offer = &state.official;
        let busy = offer.pending.is_some();
        widgets.join.set_sensitive(!busy);
        widgets.dismiss.set_sensitive(!busy);
        widgets.join.set_label(if offer.pending == Some(true) {
            "Joining…"
        } else {
            "Join space"
        });
        widgets.dismiss.set_label(if offer.pending == Some(false) {
            "Saving…"
        } else {
            "Not now"
        });
        widgets
            .error
            .set_label(offer.error.as_deref().unwrap_or_default());
        widgets.error.set_visible(offer.error.is_some());
        widgets.answers.set_visible(offer.joined.is_none());
        widgets.notice.set_visible(offer.joined.is_some());
        widgets
            .notice_text
            .set_label(offer.joined.as_deref().unwrap_or_default());
    }

    fn build_official(self: &Rc<Self>) -> Option<OfficialWindow> {
        let (space, members) = {
            let state = self.state.borrow();
            let offer = state.official.offer.as_ref()?;
            (offer.space.clone()?, offer.member_count)
        };
        let (window, root, _) = self.admin_shell("Welcome to Caper", 440);
        let answers = gtk::Box::new(gtk::Orientation::Vertical, 8);
        answers.append(&self.official_icon(&space));
        let title = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let heading = label(
            &format!("Join the official {} space?", space.name),
            &["admin-heading"],
        );
        heading.set_wrap(true);
        title.append(&heading);
        title.append(&pill(&self.images));
        answers.append(&title);
        let body = label(BODY, &[]);
        body.set_wrap(true);
        answers.append(&body);
        let mention = label("", &[]);
        mention.set_markup(
            "Anywhere in Caper, mention <b>@caper</b> (or @feedback) in a message to send it to the team.",
        );
        mention.set_wrap(true);
        answers.append(&mention);
        if members > 0 {
            answers.append(&hint(&format!(
                "{members} {}",
                if members == 1 { "member" } else { "members" }
            )));
        }
        let error = label("", &["error"]);
        error.set_wrap(true);
        error.set_visible(false);
        answers.append(&error);
        let dismiss = button("Not now", "");
        let join = button("Join space", "primary");
        answers.append(&actions(&dismiss, &join));
        root.append(&answers);
        let notice = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let notice_text = label("", &[]);
        notice_text.set_wrap(true);
        notice.append(&notice_text);
        let done = button("Done", "primary");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::End);
        row.append(&done);
        notice.append(&row);
        notice.set_visible(false);
        root.append(&notice);
        window.set_child(Some(&root));
        for (button, join) in [(&join, true), (&dismiss, false)] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.answer_official(join);
                }
            });
        }
        let weak = Rc::downgrade(self);
        done.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.state.borrow_mut().official = Offer::default();
                app.render_official();
            }
        });
        // Closing without an answer asks again next launch; an answer in
        // flight keeps it open.
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            let Some(app) = weak.upgrade() else {
                return gtk::glib::Propagation::Proceed;
            };
            if let Ok(mut state) = app.state.try_borrow_mut() {
                if state.official.pending.is_some() {
                    return gtk::glib::Propagation::Stop;
                }
                state.official = Offer::default();
            }
            if let Ok(mut window) = app.official_window.try_borrow_mut() {
                window.take();
            }
            gtk::glib::Propagation::Proceed
        });
        Some(OfficialWindow {
            window,
            answers,
            join,
            dismiss,
            error,
            notice,
            notice_text,
        })
    }

    /// The space's icon (or initial) in a 56px tile.
    fn official_icon(&self, space: &Space) -> gtk::Widget {
        let view = AvatarView::new(56, false);
        view.root.add_css_class("space-icon");
        let picture = space.icon().map(|icon| {
            (
                icon.asset.to_owned(),
                icon.url.unwrap_or_default().to_owned(),
            )
        });
        view.set(
            &self.images,
            &Avatar {
                name: space.name.clone(),
                mascot: None,
                picture,
            },
        );
        view.root.upcast()
    }

    fn answer_official(self: &Rc<Self>, join: bool) {
        {
            let mut state = self.state.borrow_mut();
            if state.official.pending.is_some() || state.official.offer.is_none() {
                return;
            }
            state.official.pending = Some(join);
            state.official.error = None;
            self.account_op(
                &state,
                if join {
                    AccountOperation::JoinOfficialSpace
                } else {
                    AccountOperation::DismissOfficialSpace
                },
            );
        }
        self.render_official();
    }
}
