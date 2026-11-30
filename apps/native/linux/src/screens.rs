//! Screen sharing in your call, worded as on web: above the call's
//! conversation, who is sharing, with Watch (or Stop sharing for your own),
//! a watched share's viewer with Full screen and Stop watching, and
//! "Still sharing your screen?". The call card's deck holds Share your
//! screen. The share itself is `caper_client::voice::Voice`'s. A child of
//! `app`.

use super::{App, clear};
use crate::images::Icon;
use crate::ui::label;
use caper_client::state::Phase;
use caper_client::voice_media::screen_share::ShareSource;
use gtk::{gdk, glib, prelude::*};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often a watched screen's picture is checked for a new frame.
const FRAME_TICK: Duration = Duration::from_millis(16);

/// What the screens area shows and the pictures it keeps current.
#[derive(Default)]
pub(super) struct Screens {
    rendered: String,
    /// Each watched screen's picture, its waiting text, whose screen it is,
    /// and the frame it shows.
    views: Vec<(gtk::Picture, Option<gtk::Label>, String, u64)>,
    ticking: bool,
    /// "Still sharing?"'s countdown and the time the share stops.
    countdown: Option<(gtk::Label, Instant)>,
}

/// A frame's pixels, lent to GDK without copying.
struct Pixels(Arc<Vec<u8>>);

impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

fn countdown_text(deadline: Instant, now: Instant) -> String {
    let seconds = deadline.saturating_duration_since(now).as_secs_f64().ceil() as u64;
    format!(
        "Your share stops in {seconds} {} unless you keep it going.",
        if seconds == 1 { "second" } else { "seconds" }
    )
}

impl App {
    /// Share your screen, or Stop sharing, for the call card's deck. Share
    /// needs the channel's Share screen bit (`stream`); a share already
    /// running keeps its Stop.
    pub(super) fn share_button(self: &Rc<Self>, stream: bool) -> Option<gtk::Button> {
        let voice = self.voice.borrow();
        let sharing = voice.share.is_some();
        if !voice.can_share() || !(stream || sharing) {
            return None;
        }
        let full = voice.shares_full();
        let button: gtk::Button = crate::app::named(
            "GtkButton",
            if sharing {
                "Stop sharing your screen"
            } else {
                "Share your screen"
            },
        );
        let image = self.images.icon_image(
            if sharing {
                Icon::ScreenShareOff
            } else {
                Icon::ScreenShare
            },
            if sharing { "#4cc970" } else { "#f3f4f5" },
            15,
        );
        image.set_halign(gtk::Align::Center);
        image.set_valign(gtk::Align::Center);
        button.set_child(Some(&image));
        button.set_tooltip_text(Some(&voice.share_tooltip()));
        button.add_css_class("call-toggle");
        if sharing {
            button.add_css_class("sharing");
        }
        if full {
            button.add_css_class("dimmed");
        }
        drop(voice);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |button| {
            if let Some(app) = weak.upgrade() {
                app.toggle_share(button);
            }
        });
        Some(button)
    }

    fn toggle_share(self: &Rc<Self>, anchor: &gtk::Button) {
        {
            let mut voice = self.voice.borrow_mut();
            if voice.share.is_some() {
                voice.stop_sharing();
                drop(voice);
                self.render_voice();
                return;
            }
            if voice.shares_full() {
                return;
            }
        }
        let choices = self.voice.borrow().share_choices();
        match choices.as_slice() {
            [] => {
                self.voice.borrow_mut().share_notice =
                    Some("This computer can\u{2019}t share its screen.".into());
                self.render_voice();
            }
            [only] if only.source == ShareSource::System => {
                self.voice.borrow_mut().share_screen(only.source.clone());
                self.render_voice();
            }
            _ => {
                let popover = gtk::Popover::new();
                popover.add_css_class("menu");
                let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
                body.set_margin_start(5);
                body.set_margin_end(5);
                body.set_margin_top(5);
                body.set_margin_bottom(5);
                let heading = label("Share your screen", &["small", "strong"]);
                heading.set_halign(gtk::Align::Start);
                heading.set_margin_start(6);
                heading.set_margin_bottom(4);
                body.append(&heading);
                for choice in choices {
                    let item = gtk::Button::new();
                    let text = label(&choice.title, &[]);
                    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    text.set_max_width_chars(36);
                    text.set_halign(gtk::Align::Start);
                    item.set_child(Some(&text));
                    item.add_css_class("flat");
                    let (weak, popover_ref) = (Rc::downgrade(self), popover.clone());
                    item.connect_clicked(move |_| {
                        popover_ref.popdown();
                        if let Some(app) = weak.upgrade() {
                            app.voice.borrow_mut().share_screen(choice.source.clone());
                            app.render_voice();
                        }
                    });
                    body.append(&item);
                }
                let scroller = gtk::ScrolledWindow::new();
                scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
                scroller.set_propagate_natural_height(true);
                scroller.set_max_content_height(360);
                scroller.set_child(Some(&body));
                popover.set_child(Some(&scroller));
                popover.set_parent(anchor);
                popover.connect_closed(|popover| {
                    let popover = popover.clone();
                    glib::idle_add_local_once(move || popover.unparent());
                });
                popover.popup();
            }
        }
    }

    /// The screens area above the conversation: shares in the call whose
    /// chat is open, and "Still sharing?". Leaving that chat stops watching.
    pub(super) fn render_screens(self: &Rc<Self>) {
        let here = {
            let Ok(state) = self.state.try_borrow() else {
                return;
            };
            let voice = self.voice.borrow();
            matches!(voice.state.phase, Phase::Connected(_))
                && state.channel.is_some()
                && state.channel.as_deref() == voice.state.active_channel()
        };
        let mut voice = self.voice.borrow_mut();
        if !here && !voice.watching.is_empty() {
            voice.unwatch_all();
        }
        let me = voice.self_id.clone();
        let sharers: Vec<(String, String)> = voice
            .sharers()
            .iter()
            .map(|person| (person.id.clone(), person.name.clone()))
            .collect();
        let notice = voice.share_notice.clone().filter(|_| here);
        let deadline = voice.share.as_ref().and_then(|share| share.check_deadline);
        let watching = voice.watching.clone();
        drop(voice);
        let key = format!(
            "{here}|{sharers:?}|{notice:?}|{watching:?}|{}",
            deadline.is_some()
        );
        let mut screens = self.screens.borrow_mut();
        if let Some((countdown, deadline)) = &screens.countdown {
            countdown.set_label(&countdown_text(*deadline, Instant::now()));
        }
        if screens.rendered == key {
            return;
        }
        screens.rendered = key;
        screens.views.clear();
        screens.countdown = None;
        let area = &self.ui.screen_shares;
        clear(area);
        if here {
            if let Some(notice) = &notice {
                let text = label(notice, &["small", "screen-share-notice"]);
                text.set_wrap(true);
                text.set_xalign(0.0);
                area.append(&text);
            }
            for (id, name) in &sharers {
                let own = *id == me;
                if !own && watching.contains(id) {
                    let (view, picture, waiting) = self.screen_view(id, name);
                    screens.views.push((picture, Some(waiting), id.clone(), 0));
                    area.append(&view);
                    continue;
                }
                area.append(&self.share_card(id, name, own));
            }
        }
        if let Some(deadline) = deadline {
            let (check, countdown) = self.share_check(deadline);
            screens.countdown = Some((countdown, deadline));
            area.append(&check);
        }
        area.set_visible(area.first_child().is_some());
        let ticking = !screens.views.is_empty() && !screens.ticking;
        if ticking {
            screens.ticking = true;
        }
        drop(screens);
        if ticking {
            self.screen_tick();
        }
    }

    /// "Maya is sharing their screen" with Watch, or your own with Stop sharing.
    fn share_card(self: &Rc<Self>, id: &str, name: &str, own: bool) -> gtk::Box {
        let card = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        card.add_css_class("screen-share-card");
        let icon = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        icon.add_css_class("screen-share-icon");
        let image = self.images.icon_image(Icon::ScreenShare, "#4cc970", 16);
        image.set_hexpand(true);
        image.set_halign(gtk::Align::Center);
        icon.append(&image);
        icon.set_valign(gtk::Align::Center);
        card.append(&icon);
        let who = if own { "You" } else { name };
        let text = gtk::Label::new(None);
        text.set_markup(&format!(
            "<b>{}</b> {} sharing {} screen",
            glib::markup_escape_text(who),
            if own { "are" } else { "is" },
            if own { "your" } else { "their" },
        ));
        text.add_css_class("screen-share-text");
        text.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text.set_xalign(0.0);
        text.set_hexpand(true);
        card.append(&text);
        let button: gtk::Button = crate::app::named(
            "GtkButton",
            &if own {
                "Stop sharing".to_owned()
            } else {
                format!("Watch {name}\u{2019}s screen")
            },
        );
        crate::app::show_text(&button, if own { "Stop sharing" } else { "Watch" });
        button.add_css_class(if own { "secondary" } else { "primary" });
        button.add_css_class("screen-share-action");
        button.set_valign(gtk::Align::Center);
        let (weak, id) = (Rc::downgrade(self), id.to_owned());
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                {
                    let mut voice = app.voice.borrow_mut();
                    if own {
                        voice.stop_sharing();
                    } else {
                        voice.watch(&id);
                    }
                }
                app.render_voice();
            }
        });
        card.append(&button);
        card
    }

    /// A watched screen: its picture, the sharer's name, Full screen and
    /// Stop watching. Double-clicking it shows it full screen too.
    fn screen_view(
        self: &Rc<Self>,
        id: &str,
        name: &str,
    ) -> (gtk::Overlay, gtk::Picture, gtk::Label) {
        let view = gtk::Overlay::new();
        view.add_css_class("screen-view");
        crate::app::rename(view.upcast_ref(), &format!("{name}\u{2019}s screen"));
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_hexpand(true);
        picture.set_size_request(-1, 360);
        view.set_child(Some(&picture));
        let waiting = label(
            &format!("Connecting to {name}\u{2019}s screen\u{2026}"),
            &["small", "muted"],
        );
        waiting.set_halign(gtk::Align::Center);
        waiting.set_valign(gtk::Align::Center);
        view.add_overlay(&waiting);
        let caption = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        caption.add_css_class("screen-view-caption");
        caption.set_valign(gtk::Align::End);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("live-dot");
        dot.set_valign(gtk::Align::Center);
        caption.append(&dot);
        let who = label(name, &["small", "strong"]);
        who.set_ellipsize(gtk::pango::EllipsizeMode::End);
        who.set_hexpand(true);
        who.set_xalign(0.0);
        caption.append(&who);
        let full: gtk::Button = crate::app::named(
            "GtkButton",
            &format!("Show {name}\u{2019}s screen full screen"),
        );
        full.set_child(Some(&self.images.icon_image(Icon::Maximize, "#ffffff", 16)));
        full.set_tooltip_text(Some("Full screen"));
        full.add_css_class("flat");
        let (weak, person, title) = (Rc::downgrade(self), id.to_owned(), name.to_owned());
        full.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.full_screen(&person, &title);
            }
        });
        caption.append(&full);
        let close: gtk::Button = crate::app::named(
            "GtkButton",
            &format!("Stop watching {name}\u{2019}s screen"),
        );
        close.set_child(Some(&self.images.icon_image(Icon::Close, "#ffffff", 16)));
        close.set_tooltip_text(Some("Stop watching"));
        close.add_css_class("flat");
        let (weak, person) = (Rc::downgrade(self), id.to_owned());
        close.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().unwatch(&person);
                app.render_voice();
            }
        });
        caption.append(&close);
        view.add_overlay(&caption);
        let twice = gtk::GestureClick::new();
        let (weak, person, title) = (Rc::downgrade(self), id.to_owned(), name.to_owned());
        twice.connect_pressed(move |_, presses, _, _| {
            if presses == 2
                && let Some(app) = weak.upgrade()
            {
                app.full_screen(&person, &title);
            }
        });
        picture.add_controller(twice);
        (view, picture, waiting)
    }

    /// A watched screen in a full-screen window of its own; Escape, a
    /// double click or closing it returns.
    fn full_screen(self: &Rc<Self>, id: &str, name: &str) {
        let window = gtk::Window::new();
        window.set_title(Some(&format!("{name}\u{2019}s screen")));
        window.set_transient_for(Some(&self.ui.window));
        window.add_css_class("screen-full");
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        window.set_child(Some(&picture));
        let keys = gtk::EventControllerKey::new();
        let closing = window.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                closing.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);
        let twice = gtk::GestureClick::new();
        let closing = window.clone();
        twice.connect_pressed(move |_, presses, _, _| {
            if presses == 2 {
                closing.close();
            }
        });
        picture.add_controller(twice);
        self.screens
            .borrow_mut()
            .views
            .push((picture, None, id.to_owned(), 0));
        window.fullscreen();
        window.present();
        let start = {
            let mut screens = self.screens.borrow_mut();
            !std::mem::replace(&mut screens.ticking, true)
        };
        if start {
            self.screen_tick();
        }
    }

    /// Keeps watched screens' pictures current while any shows.
    fn screen_tick(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(FRAME_TICK, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let voice = app.voice.borrow();
            let mut screens = app.screens.borrow_mut();
            let watching = &voice.watching;
            screens.views.retain(|(picture, _, id, _)| {
                picture.root().is_some_and(|root| root.is_visible()) && watching.contains(id)
            });
            if screens.views.is_empty() {
                screens.ticking = false;
                return glib::ControlFlow::Break;
            }
            for (picture, waiting, id, shown) in &mut screens.views {
                let Some(frame) = voice.screen_frame(id) else {
                    continue;
                };
                if frame.sequence == *shown {
                    continue;
                }
                *shown = frame.sequence;
                let bytes = glib::Bytes::from_owned(Pixels(frame.pixels.clone()));
                let texture = gdk::MemoryTexture::new(
                    frame.width as i32,
                    frame.height as i32,
                    gdk::MemoryFormat::B8g8r8a8,
                    &bytes,
                    frame.width as usize * 4,
                );
                picture.set_paintable(Some(&texture));
                if let Some(waiting) = waiting.take() {
                    waiting.set_visible(false);
                }
            }
            glib::ControlFlow::Continue
        });
    }

    /// "Still sharing your screen?" with Stop sharing and Keep sharing.
    fn share_check(self: &Rc<Self>, deadline: Instant) -> (gtk::Box, gtk::Label) {
        let check = gtk::Box::new(gtk::Orientation::Vertical, 6);
        check.add_css_class("share-check");
        crate::app::rename(check.upcast_ref(), "Still sharing your screen?");
        let title = label("Still sharing your screen?", &["strong"]);
        title.set_xalign(0.0);
        check.append(&title);
        let detail = label(
            &countdown_text(deadline, Instant::now()),
            &["small", "muted"],
        );
        detail.set_xalign(0.0);
        detail.set_wrap(true);
        check.append(&detail);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_halign(gtk::Align::End);
        let stop = gtk::Button::with_label("Stop sharing");
        stop.add_css_class("secondary");
        let weak = Rc::downgrade(self);
        stop.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().stop_sharing();
                app.render_voice();
            }
        });
        actions.append(&stop);
        let keep = gtk::Button::with_label("Keep sharing");
        keep.add_css_class("primary");
        let weak = Rc::downgrade(self);
        keep.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().keep_sharing();
                app.render_voice();
            }
        });
        actions.append(&keep);
        check.append(&actions);
        glib::idle_add_local_once(move || {
            keep.grab_focus();
        });
        (check, detail)
    }
}

#[cfg(test)]
mod tests {
    use super::countdown_text;
    use std::time::{Duration, Instant};

    #[test]
    fn countdown_rounds_up_and_says_second_once() {
        let now = Instant::now();
        assert_eq!(
            countdown_text(now + Duration::from_millis(59_100), now),
            "Your share stops in 60 seconds unless you keep it going."
        );
        assert_eq!(
            countdown_text(now + Duration::from_millis(400), now),
            "Your share stops in 1 second unless you keep it going."
        );
        assert_eq!(
            countdown_text(now, now + Duration::from_secs(3)),
            "Your share stops in 0 seconds unless you keep it going."
        );
    }
}
