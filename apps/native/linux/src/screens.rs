//! Screen sharing in your call, worded as on web: above the call's
//! conversation, who is sharing, with Watch (or a live local self-preview with
//! Hide preview and Stop sharing for your own), a watched share's viewer with
//! Full screen and Stop watching, and "Still sharing your screen?". The call
//! card's deck holds Share your screen, opening a visual thumbnail picker on
//! X11 (or the desktop portal on Wayland) with an echo-free Share audio toggle.

use super::{App, clear};
use crate::images::Icon;
use crate::ui::label;
use caper_client::state::Phase;
use caper_client::voice_media::screen_share::{
    LiveThumbnails, PickerKind, ShareChoice, ShareSource, ShareThumbnail,
};
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often a watched or local screen's picture is checked for a new frame.
const FRAME_TICK: Duration = Duration::from_millis(16);

/// What the screens area shows and the pictures it keeps current.
#[derive(Default)]
pub(super) struct Screens {
    rendered: String,
    /// Each watched screen's picture, its waiting text, whose screen it is,
    /// and the frame it shows.
    views: Vec<(gtk::Picture, Option<gtk::Label>, String, u64)>,
    /// Local preview pictures of your own active screen share.
    own_views: Vec<(gtk::Picture, Option<gtk::Label>, u64)>,
    /// Whether the user hid their own live screen-share preview.
    preview_hidden: bool,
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

/// Whether `picture`'s window is on screen: shown and not minimized.
fn on_screen(picture: &gtk::Picture) -> bool {
    picture
        .root()
        .and_downcast::<gtk::Window>()
        .is_some_and(|window| {
            window.is_visible()
                && !window
                    .surface()
                    .and_then(|surface| surface.downcast::<gdk::Toplevel>().ok())
                    .is_some_and(|top| top.state().contains(gdk::ToplevelState::MINIMIZED))
        })
}

fn bgra_texture(width: u32, height: u32, pixels: Arc<Vec<u8>>) -> gdk::MemoryTexture {
    let bytes = glib::Bytes::from_owned(Pixels(pixels));
    gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        width as usize * 4,
    )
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
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.toggle_share();
            }
        });
        Some(button)
    }

    fn toggle_share(self: &Rc<Self>) {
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
        let (choices, audio_supported) = {
            let voice = self.voice.borrow();
            (voice.share_choices(), voice.supports_screen_audio())
        };
        match choices.as_slice() {
            [] => {
                self.voice.borrow_mut().share_notice =
                    Some("This computer can\u{2019}t share its screen.".into());
                self.render_voice();
            }
            [only] if only.source == ShareSource::System => {
                self.voice.borrow_mut().share_screen(
                    only.source.clone(),
                    "Your screen".into(),
                    audio_supported,
                );
                self.render_voice();
            }
            _ => self.open_share_picker(choices, audio_supported),
        }
    }

    /// Alt-Tab style visual screen & window picker modal (X11).
    fn open_share_picker(self: &Rc<Self>, choices: Vec<ShareChoice>, audio_supported: bool) {
        let dialog = gtk::Window::new();
        dialog.set_title(Some("Share your screen"));
        dialog.set_transient_for(Some(&self.ui.window));
        dialog.set_modal(true);
        dialog.set_default_size(680, 540);
        dialog.add_css_class("share-picker-dialog");

        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.set_margin_start(18);
        root.set_margin_end(18);
        root.set_margin_top(16);
        root.set_margin_bottom(16);

        // Header row: icon + title + refresh.
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        badge.add_css_class("screen-share-icon");
        let icon = self.images.icon_image(Icon::ScreenShare, "#4cc970", 16);
        icon.set_hexpand(true);
        icon.set_halign(gtk::Align::Center);
        badge.append(&icon);
        header.append(&badge);
        let heading = label("Share your screen", &["strong"]);
        heading.set_hexpand(true);
        heading.set_xalign(0.0);
        header.append(&heading);
        let refresh = gtk::Button::new();
        refresh.set_child(Some(&self.images.icon_image(Icon::Retry, "#f4f4f6", 15)));
        refresh.set_tooltip_text(Some("Refresh screens and windows"));
        refresh.add_css_class("flat");
        header.append(&refresh);
        root.append(&header);

        let screens_count = choices
            .iter()
            .filter(|c| matches!(c.source, ShareSource::Screen(_)))
            .count();
        let windows_count = choices
            .iter()
            .filter(|c| matches!(c.source, ShareSource::Window(_)))
            .count();

        // Segmented tabs: Screens | Windows.
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        tabs.add_css_class("share-picker-tabs");
        let screens_tab = gtk::ToggleButton::with_label(&format!("Screens ({screens_count})"));
        let windows_tab = gtk::ToggleButton::with_label(&format!("Windows ({windows_count})"));
        windows_tab.set_group(Some(&screens_tab));
        screens_tab.add_css_class("share-picker-tab");
        windows_tab.add_css_class("share-picker-tab");
        tabs.append(&screens_tab);
        tabs.append(&windows_tab);
        root.append(&tabs);

        let selected: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let share_btn = gtk::Button::with_label("Share");
        share_btn.add_css_class("primary");

        let audio_switch = gtk::Switch::new();
        audio_switch.set_active(audio_supported);
        audio_switch.set_sensitive(audio_supported);
        audio_switch.set_valign(gtk::Align::Center);

        let grid = gtk::FlowBox::new();
        grid.set_selection_mode(gtk::SelectionMode::Single);
        grid.set_activate_on_single_click(false);
        grid.set_homogeneous(true);
        grid.set_row_spacing(10);
        grid.set_column_spacing(10);
        grid.set_min_children_per_line(1);
        grid.set_max_children_per_line(3);
        grid.set_valign(gtk::Align::Start);

        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&grid));
        root.append(&scroller);

        // Store per-choice thumbnail picture + detail label so live captures update in place.
        type PickerCard = (usize, gtk::Picture, gtk::Label, gtk::Label);
        type CachedThumb = Option<(Option<ShareThumbnail>, String)>;
        let cards: Rc<RefCell<Vec<PickerCard>>> = Rc::new(RefCell::new(Vec::new()));
        let choices = Rc::new(choices);

        let show_screens = Rc::new(Cell::new(screens_count > 0));
        if screens_count > 0 {
            screens_tab.set_active(true);
        } else {
            windows_tab.set_active(true);
        }

        // Cache captured thumbnails so switching tabs preserves loaded previews.
        let thumb_cache: Rc<RefCell<Vec<CachedThumb>>> =
            Rc::new(RefCell::new(vec![None; choices.len()]));

        let populate: Rc<dyn Fn(bool)> = {
            let grid = grid.clone();
            let choices = choices.clone();
            let cards = cards.clone();
            let thumb_cache = thumb_cache.clone();
            let selected = selected.clone();
            let share_btn = share_btn.clone();
            let images = self.images.clone();
            Rc::new(move |only_screens: bool| {
                while let Some(child) = grid.first_child() {
                    grid.remove(&child);
                }
                cards.borrow_mut().clear();
                grid.set_max_children_per_line(if only_screens { 2 } else { 3 });
                let mut first_idx = None;
                let cache = thumb_cache.borrow();
                for (idx, choice) in choices.iter().enumerate() {
                    let is_screen = matches!(choice.source, ShareSource::Screen(_));
                    if is_screen != only_screens {
                        continue;
                    }
                    if first_idx.is_none() {
                        first_idx = Some(idx);
                    }
                    let tile = gtk::Box::new(gtk::Orientation::Vertical, 6);
                    tile.add_css_class("share-picker-card");

                    let frame = gtk::Overlay::new();
                    frame.add_css_class("share-picker-thumb");
                    let picture = gtk::Picture::new();
                    picture.set_content_fit(gtk::ContentFit::Contain);
                    picture.set_can_shrink(true);
                    picture.set_size_request(180, 108);
                    frame.set_child(Some(&picture));

                    let placeholder = label("Loading preview\u{2026}", &["small", "muted"]);
                    placeholder.set_halign(gtk::Align::Center);
                    placeholder.set_valign(gtk::Align::Center);
                    frame.add_overlay(&placeholder);
                    tile.append(&frame);

                    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    let mini_icon = images.icon_image(Icon::ScreenShare, "#8f919c", 13);
                    title_row.append(&mini_icon);
                    let title = label(&choice.title, &["small", "strong"]);
                    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    title.set_xalign(0.0);
                    title.set_hexpand(true);
                    title_row.append(&title);
                    tile.append(&title_row);

                    let default_detail = if is_screen {
                        "Display"
                    } else {
                        "Application window"
                    };
                    let detail = label(
                        if choice.detail.is_empty() {
                            default_detail
                        } else {
                            &choice.detail
                        },
                        &["small", "muted"],
                    );
                    detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    detail.set_xalign(0.0);
                    tile.append(&detail);

                    if let Some((thumb, cached_detail)) = &cache[idx] {
                        if let Some(t) = thumb {
                            picture.set_paintable(Some(&bgra_texture(
                                t.width,
                                t.height,
                                t.pixels.clone(),
                            )));
                            placeholder.set_visible(false);
                        } else if cached_detail.contains("Minimized") {
                            placeholder.set_label("Minimized");
                        } else {
                            placeholder.set_label("Preview unavailable");
                        }
                        if !cached_detail.is_empty() {
                            detail.set_label(cached_detail);
                        }
                    }

                    let child = gtk::FlowBoxChild::new();
                    child.set_child(Some(&tile));
                    child.set_widget_name(&idx.to_string());
                    child.set_cursor_from_name(Some("pointer"));
                    grid.insert(&child, -1);
                    cards.borrow_mut().push((idx, picture, placeholder, detail));
                }
                if let Some(first) = grid.first_child()
                    && let Ok(fc) = first.downcast::<gtk::FlowBoxChild>()
                {
                    grid.select_child(&fc);
                }
                *selected.borrow_mut() = first_idx;
                share_btn.set_sensitive(first_idx.is_some());
            })
        };

        populate(show_screens.get());

        // Continuous live thumbnail capture while the picker stays open.
        let (tx, rx) = async_channel::unbounded::<(usize, Option<ShareThumbnail>, String)>();
        let sources: Vec<ShareSource> = choices.iter().map(|c| c.source.clone()).collect();
        let initial_tab = if show_screens.get() {
            PickerKind::Screens
        } else {
            PickerKind::Windows
        };
        let live: Rc<RefCell<Option<LiveThumbnails>>> =
            Rc::new(RefCell::new(Some(LiveThumbnails::start(
                sources,
                initial_tab,
                *selected.borrow(),
                move |idx, thumb, detail| tx.send_blocking((idx, thumb, detail)).is_ok(),
            ))));

        // Selection change & double-click activation.
        {
            let selected = selected.clone();
            let share_btn = share_btn.clone();
            let live = live.clone();
            grid.connect_selected_children_changed(move |flow| {
                let picked = flow
                    .selected_children()
                    .first()
                    .and_then(|c| c.widget_name().parse::<usize>().ok());
                *selected.borrow_mut() = picked;
                share_btn.set_sensitive(picked.is_some());
                if let Some(worker) = live.borrow().as_ref() {
                    worker.set_selected(picked);
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            let choices = choices.clone();
            let audio_switch = audio_switch.clone();
            let dialog_ref = dialog.clone();
            grid.connect_child_activated(move |_, child| {
                if let Ok(idx) = child.widget_name().parse::<usize>()
                    && let Some(choice) = choices.get(idx)
                    && let Some(app) = weak.upgrade()
                {
                    let audio = audio_switch.is_sensitive() && audio_switch.is_active();
                    dialog_ref.close();
                    app.voice.borrow_mut().share_screen(
                        choice.source.clone(),
                        choice.title.clone(),
                        audio,
                    );
                    app.render_voice();
                }
            });
        }

        {
            let populate = populate.clone();
            let show_screens = show_screens.clone();
            let selected = selected.clone();
            let live = live.clone();
            screens_tab.connect_toggled(move |btn| {
                if btn.is_active() {
                    show_screens.set(true);
                    populate(true);
                    if let Some(worker) = live.borrow().as_ref() {
                        worker.set_tab(PickerKind::Screens);
                        worker.set_selected(*selected.borrow());
                    }
                }
            });
        }
        {
            let populate = populate.clone();
            let show_screens = show_screens.clone();
            let selected = selected.clone();
            let live = live.clone();
            windows_tab.connect_toggled(move |btn| {
                if btn.is_active() {
                    show_screens.set(false);
                    populate(false);
                    if let Some(worker) = live.borrow().as_ref() {
                        worker.set_tab(PickerKind::Windows);
                        worker.set_selected(*selected.borrow());
                    }
                }
            });
        }

        // Footer: Share audio switch + Cancel + Share.
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        footer.add_css_class("share-picker-footer");
        let audio_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        audio_box.add_css_class("share-picker-audio");
        audio_box.set_hexpand(true);
        audio_box.set_valign(gtk::Align::Center);
        audio_box.append(&audio_switch);
        let audio_title = label(
            if audio_supported {
                "Share sound"
            } else {
                "Sound unavailable"
            },
            if audio_supported {
                &["small", "strong"]
            } else {
                &["small", "muted"]
            },
        );
        audio_title.set_xalign(0.0);
        audio_box.append(&audio_title);
        if audio_supported {
            audio_box.add_css_class("interactive");
            audio_box.set_cursor_from_name(Some("pointer"));
            let click = gtk::GestureClick::new();
            let audio_switch = audio_switch.clone();
            click.connect_released(move |_, _, _, _| {
                audio_switch.set_active(!audio_switch.is_active());
            });
            audio_title.add_controller(click);
        }
        footer.append(&audio_box);

        let cancel_btn = gtk::Button::with_label("Cancel");
        cancel_btn.add_css_class("secondary");
        let dialog_cancel = dialog.clone();
        cancel_btn.connect_clicked(move |_| dialog_cancel.close());
        footer.append(&cancel_btn);

        {
            let weak = Rc::downgrade(self);
            let choices = choices.clone();
            let selected = selected.clone();
            let audio_switch = audio_switch.clone();
            let dialog_ok = dialog.clone();
            share_btn.connect_clicked(move |_| {
                if let Some(idx) = *selected.borrow()
                    && let Some(choice) = choices.get(idx)
                    && let Some(app) = weak.upgrade()
                {
                    let audio = audio_switch.is_sensitive() && audio_switch.is_active();
                    dialog_ok.close();
                    app.voice.borrow_mut().share_screen(
                        choice.source.clone(),
                        choice.title.clone(),
                        audio,
                    );
                    app.render_voice();
                }
            });
        }
        footer.append(&share_btn);
        root.append(&footer);

        // Refresh button re-opens the picker with fresh windows/screens.
        {
            let weak = Rc::downgrade(self);
            let dialog_ref = dialog.clone();
            refresh.connect_clicked(move |_| {
                dialog_ref.close();
                if let Some(app) = weak.upgrade() {
                    app.toggle_share();
                }
            });
        }

        // Escape closes the picker.
        let keys = gtk::EventControllerKey::new();
        let dialog_esc = dialog.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                dialog_esc.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        dialog.add_controller(keys);

        {
            let cards = cards.clone();
            let thumb_cache = thumb_cache.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Ok((idx, thumb, detail)) = rx.recv().await {
                    let minimized = detail.contains("Minimized");
                    let had_thumb = if let Some(slot) = thumb_cache.borrow_mut().get_mut(idx) {
                        let prev = slot.as_ref().and_then(|(t, _)| t.clone());
                        let prev_detail = slot.as_ref().map(|(_, d)| d.clone()).unwrap_or_default();
                        let next_thumb = if thumb.is_some() {
                            thumb.clone()
                        } else if minimized {
                            None
                        } else {
                            prev.clone()
                        };
                        let next_detail = if detail.is_empty() {
                            prev_detail
                        } else {
                            detail.clone()
                        };
                        *slot = Some((next_thumb, next_detail));
                        prev.is_some()
                    } else {
                        false
                    };
                    for (card_idx, picture, placeholder, detail_lbl) in cards.borrow().iter() {
                        if *card_idx != idx {
                            continue;
                        }
                        if let Some(t) = &thumb {
                            picture.set_paintable(Some(&bgra_texture(
                                t.width,
                                t.height,
                                t.pixels.clone(),
                            )));
                            placeholder.set_visible(false);
                        } else if minimized {
                            picture.set_paintable(gdk::Paintable::NONE);
                            placeholder.set_label("Minimized");
                            placeholder.set_visible(true);
                        } else if !had_thumb {
                            placeholder.set_label("Preview unavailable");
                        }
                        if !detail.is_empty() {
                            detail_lbl.set_label(&detail);
                        }
                    }
                }
            });
        }
        {
            let live = live.clone();
            dialog.connect_close_request(move |_| {
                live.borrow_mut().take();
                glib::Propagation::Proceed
            });
        }
        dialog.connect_destroy(move |_| {
            live.borrow_mut().take();
        });

        dialog.set_child(Some(&root));
        dialog.present();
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
        let own_share = voice
            .share
            .as_ref()
            .map(|share| (share.title.clone(), share.audio));
        let notice = voice.share_notice.clone().filter(|_| here);
        let deadline = voice.share.as_ref().and_then(|share| share.check_deadline);
        let watching = voice.watching.clone();
        drop(voice);
        let preview_hidden = self.screens.borrow().preview_hidden;
        let key = format!(
            "{here}|{sharers:?}|{own_share:?}|{preview_hidden}|{notice:?}|{watching:?}|{}",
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
        screens.own_views.clear();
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
                if own && !preview_hidden {
                    let (title, audio) = own_share
                        .clone()
                        .unwrap_or_else(|| ("Your screen".to_owned(), false));
                    let (view, picture, waiting) = self.own_screen_view(&title, audio);
                    screens.own_views.push((picture, Some(waiting), 0));
                    area.append(&view);
                    continue;
                }
                if !own && watching.contains(id) {
                    let (view, picture, waiting) = self.screen_view(id, name);
                    screens.views.push((picture, Some(waiting), id.clone(), 0));
                    area.append(&view);
                    continue;
                }
                area.append(&self.share_card(id, name, own, own_share.as_ref()));
            }
        }
        if let Some(deadline) = deadline {
            let (check, countdown) = self.share_check(deadline);
            screens.countdown = Some((countdown, deadline));
            area.append(&check);
        }
        area.set_visible(area.first_child().is_some());
        let ticking =
            (!screens.views.is_empty() || !screens.own_views.is_empty()) && !screens.ticking;
        if ticking {
            screens.ticking = true;
        }
        drop(screens);
        if ticking {
            self.screen_tick();
        }
    }

    /// "Maya is sharing their screen" with Watch, or your own collapsed share
    /// with Show preview and Stop sharing.
    fn share_card(
        self: &Rc<Self>,
        id: &str,
        name: &str,
        own: bool,
        own_share: Option<&(String, bool)>,
    ) -> gtk::Box {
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
        if own {
            let suffix = match own_share {
                Some((title, true)) if !title.is_empty() => format!(" ({title} \u{b7} Audio on)"),
                Some((title, false)) if !title.is_empty() => format!(" ({title})"),
                Some((_, true)) => " (Audio on)".to_owned(),
                _ => String::new(),
            };
            text.set_markup(&format!(
                "<b>You</b> are sharing your screen{}",
                glib::markup_escape_text(&suffix),
            ));
        } else {
            text.set_markup(&format!(
                "<b>{}</b> is sharing their screen",
                glib::markup_escape_text(who),
            ));
        }
        text.add_css_class("screen-share-text");
        text.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text.set_xalign(0.0);
        text.set_hexpand(true);
        card.append(&text);
        if own {
            let show: gtk::Button = crate::app::named("GtkButton", "Show screen share preview");
            crate::app::show_text(&show, "Show preview");
            show.add_css_class("secondary");
            show.set_valign(gtk::Align::Center);
            let weak = Rc::downgrade(self);
            show.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.screens.borrow_mut().preview_hidden = false;
                    app.render_screens();
                }
            });
            card.append(&show);
        }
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

    /// Live local preview of your own active share (zero SFU bandwidth).
    fn own_screen_view(
        self: &Rc<Self>,
        title: &str,
        audio: bool,
    ) -> (gtk::Overlay, gtk::Picture, gtk::Label) {
        let view = gtk::Overlay::new();
        view.add_css_class("screen-view");
        crate::app::rename(view.upcast_ref(), "Your shared screen preview");
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_hexpand(true);
        picture.set_size_request(-1, 280);
        view.set_child(Some(&picture));
        let waiting = label("Starting your screen preview\u{2026}", &["small", "muted"]);
        waiting.set_halign(gtk::Align::Center);
        waiting.set_valign(gtk::Align::Center);
        view.add_overlay(&waiting);
        let caption = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        caption.add_css_class("screen-view-caption");
        caption.set_halign(gtk::Align::Center);
        caption.set_valign(gtk::Align::End);
        caption.set_margin_bottom(12);
        caption.set_margin_start(12);
        caption.set_margin_end(12);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("live-dot");
        dot.set_valign(gtk::Align::Center);
        caption.append(&dot);
        let heading = if title.is_empty() {
            "Your screen".to_owned()
        } else {
            format!("Your screen \u{b7} {title}")
        };
        let who = label(&heading, &["small", "strong"]);
        who.set_ellipsize(gtk::pango::EllipsizeMode::End);
        who.set_max_width_chars(28);
        who.set_xalign(0.0);
        caption.append(&who);
        let sound_icon = self.images.icon_image(
            if audio { Icon::Volume } else { Icon::VolumeOff },
            if audio { "#4cc970" } else { "#9c9ea8" },
            14,
        );
        sound_icon.set_tooltip_text(Some(if audio { "Sharing audio" } else { "Audio off" }));
        caption.append(&sound_icon);
        let hide: gtk::Button = crate::app::named("GtkButton", "Hide screen share preview");
        hide.set_child(Some(&self.images.icon_image(Icon::EyeOff, "#f4f4f6", 15)));
        hide.set_tooltip_text(Some("Hide preview"));
        hide.add_css_class("flat");
        let weak = Rc::downgrade(self);
        hide.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.screens.borrow_mut().preview_hidden = true;
                app.render_screens();
            }
        });
        caption.append(&hide);
        let full: gtk::Button =
            crate::app::named("GtkButton", "Show your screen preview full screen");
        full.set_child(Some(&self.images.icon_image(Icon::Maximize, "#f4f4f6", 15)));
        full.set_tooltip_text(Some("Full screen"));
        full.add_css_class("flat");
        let (weak, title_owned) = (Rc::downgrade(self), title.to_owned());
        full.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.full_screen_own(&title_owned);
            }
        });
        caption.append(&full);
        let stop: gtk::Button = crate::app::named("GtkButton", "Stop sharing");
        crate::app::show_text(&stop, "Stop sharing");
        stop.add_css_class("screen-dock-stop");
        let weak = Rc::downgrade(self);
        stop.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().stop_sharing();
                app.render_voice();
            }
        });
        caption.append(&stop);
        view.add_overlay(&caption);
        let twice = gtk::GestureClick::new();
        let (weak, title_owned) = (Rc::downgrade(self), title.to_owned());
        twice.connect_pressed(move |_, presses, _, _| {
            if presses == 2
                && let Some(app) = weak.upgrade()
            {
                app.full_screen_own(&title_owned);
            }
        });
        picture.add_controller(twice);
        (view, picture, waiting)
    }

    fn full_screen_own(self: &Rc<Self>, title: &str) {
        let window = gtk::Window::new();
        window.set_title(Some(&if title.is_empty() {
            "Your screen preview".to_owned()
        } else {
            format!("Your screen \u{b7} {title}")
        }));
        window.set_transient_for(Some(&self.ui.window));
        window.add_css_class("screen-full");
        self.resume_with(&window);
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&picture));
        let dock = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        dock.add_css_class("screen-view-caption");
        dock.set_halign(gtk::Align::Center);
        dock.set_valign(gtk::Align::End);
        dock.set_margin_bottom(16);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("live-dot");
        dot.set_valign(gtk::Align::Center);
        dock.append(&dot);
        let heading = if title.is_empty() {
            "Your screen".to_owned()
        } else {
            format!("Your screen \u{b7} {title}")
        };
        let who = label(&heading, &["small", "strong"]);
        who.set_ellipsize(gtk::pango::EllipsizeMode::End);
        who.set_max_width_chars(32);
        dock.append(&who);
        let stop = gtk::Button::with_label("Stop sharing");
        stop.add_css_class("screen-dock-stop");
        let (weak, closing_stop) = (Rc::downgrade(self), window.clone());
        stop.connect_clicked(move |_| {
            closing_stop.close();
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().stop_sharing();
                app.render_voice();
            }
        });
        dock.append(&stop);
        let exit = gtk::Button::new();
        exit.set_child(Some(&self.images.icon_image(Icon::Close, "#f4f4f6", 15)));
        exit.set_tooltip_text(Some("Exit full screen"));
        exit.add_css_class("flat");
        let closing_btn = window.clone();
        exit.connect_clicked(move |_| closing_btn.close());
        dock.append(&exit);
        overlay.add_overlay(&dock);
        window.set_child(Some(&overlay));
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
        self.screens.borrow_mut().own_views.push((picture, None, 0));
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
        caption.set_halign(gtk::Align::Center);
        caption.set_valign(gtk::Align::End);
        caption.set_margin_bottom(12);
        caption.set_margin_start(12);
        caption.set_margin_end(12);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("live-dot");
        dot.set_valign(gtk::Align::Center);
        caption.append(&dot);
        let who = label(name, &["small", "strong"]);
        who.set_ellipsize(gtk::pango::EllipsizeMode::End);
        who.set_max_width_chars(28);
        who.set_xalign(0.0);
        caption.append(&who);
        let full: gtk::Button = crate::app::named(
            "GtkButton",
            &format!("Show {name}\u{2019}s screen full screen"),
        );
        full.set_child(Some(&self.images.icon_image(Icon::Maximize, "#f4f4f6", 15)));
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
        close.set_child(Some(&self.images.icon_image(Icon::Close, "#f4f4f6", 15)));
        close.set_tooltip_text(Some("Stop watching"));
        close.add_css_class("flat");
        close.add_css_class("screen-dock-close");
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
        self.resume_with(&window);
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&picture));
        let dock = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        dock.add_css_class("screen-view-caption");
        dock.set_halign(gtk::Align::Center);
        dock.set_valign(gtk::Align::End);
        dock.set_margin_bottom(16);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("live-dot");
        dot.set_valign(gtk::Align::Center);
        dock.append(&dot);
        let who = label(name, &["small", "strong"]);
        who.set_ellipsize(gtk::pango::EllipsizeMode::End);
        who.set_max_width_chars(32);
        dock.append(&who);
        let stop = gtk::Button::with_label("Stop watching");
        stop.add_css_class("screen-dock-stop");
        let (weak, person, closing_stop) = (Rc::downgrade(self), id.to_owned(), window.clone());
        stop.connect_clicked(move |_| {
            closing_stop.close();
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().unwatch(&person);
                app.render_voice();
            }
        });
        dock.append(&stop);
        let exit = gtk::Button::new();
        exit.set_child(Some(&self.images.icon_image(Icon::Close, "#f4f4f6", 15)));
        exit.set_tooltip_text(Some("Exit full screen"));
        exit.add_css_class("flat");
        let closing_btn = window.clone();
        exit.connect_clicked(move |_| closing_btn.close());
        dock.append(&exit);
        overlay.add_overlay(&dock);
        window.set_child(Some(&overlay));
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

    /// Restarts the screen pictures' timer, parked while their windows were
    /// minimized.
    pub(super) fn screens_resume(self: &Rc<Self>) {
        let start = {
            let mut screens = self.screens.borrow_mut();
            (!screens.views.is_empty() || !screens.own_views.is_empty())
                && !std::mem::replace(&mut screens.ticking, true)
        };
        if start {
            self.screen_tick();
        }
    }

    /// Resumes the screen pictures when full-screen `window` is restored.
    fn resume_with(self: &Rc<Self>, window: &gtk::Window) {
        let weak = Rc::downgrade(self);
        window.connect_realize(move |window| {
            let Some(top) = window
                .surface()
                .and_then(|surface| surface.downcast::<gdk::Toplevel>().ok())
            else {
                return;
            };
            let weak = weak.clone();
            top.connect_state_notify(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.screens_resume();
                }
            });
        });
    }

    /// Keeps watched and local preview screens' pictures current while any shows.
    fn screen_tick(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(FRAME_TICK, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let voice = app.voice.borrow();
            let mut screens = app.screens.borrow_mut();
            let watching = &voice.watching;
            let sharing = voice.share.is_some();
            screens.views.retain(|(picture, _, id, _)| {
                picture.root().is_some_and(|root| root.is_visible()) && watching.contains(id)
            });
            screens.own_views.retain(|(picture, _, _)| {
                picture.root().is_some_and(|root| root.is_visible()) && sharing
            });
            if screens.views.is_empty() && screens.own_views.is_empty() {
                screens.ticking = false;
                return glib::ControlFlow::Break;
            }
            // Parked while every picture's window is minimized; showing one
            // again starts it (`screens_resume`).
            let shown = screens.views.iter().map(|view| &view.0);
            if !shown
                .chain(screens.own_views.iter().map(|view| &view.0))
                .any(on_screen)
            {
                screens.ticking = false;
                return glib::ControlFlow::Break;
            }
            let is_minimized = |picture: &gtk::Picture| {
                picture
                    .root()
                    .and_then(|root| root.surface())
                    .and_then(|s| s.downcast::<gdk::Toplevel>().ok())
                    .is_some_and(|top| top.state().contains(gdk::ToplevelState::MINIMIZED))
            };
            for (picture, waiting, id, shown) in &mut screens.views {
                if is_minimized(picture) {
                    continue;
                }
                let Some(frame) = voice.screen_frame(id) else {
                    continue;
                };
                if frame.sequence == *shown {
                    continue;
                }
                *shown = frame.sequence;
                let texture = bgra_texture(frame.width, frame.height, frame.pixels.clone());
                picture.set_paintable(Some(&texture));
                if let Some(waiting) = waiting.take() {
                    waiting.set_visible(false);
                }
            }
            if screens
                .own_views
                .iter()
                .any(|(picture, _, _)| !is_minimized(picture))
                && let Some(own_frame) = voice.own_screen_frame()
            {
                for (picture, waiting, shown) in &mut screens.own_views {
                    if is_minimized(picture) || own_frame.sequence == *shown {
                        continue;
                    }
                    *shown = own_frame.sequence;
                    let texture =
                        bgra_texture(own_frame.width, own_frame.height, own_frame.pixels.clone());
                    picture.set_paintable(Some(&texture));
                    if let Some(waiting) = waiting.take() {
                        waiting.set_visible(false);
                    }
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
