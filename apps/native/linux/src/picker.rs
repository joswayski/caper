//! The reaction picker, as on the egui desktop: the shared Twemoji catalog
//! by category, searchable, in web's order (`caper_client::emoji`).
//! Reaction pickers also offer your spaces' custom emoji, one category per
//! space after the standard ones, and **Add emoji** when you may add some
//! (`caper_client::custom_emoji`); message text stays standard.

use crate::app::named;
use crate::images::{Avatar, AvatarView, Icon, Images};
use crate::ui::label;
use caper_client::custom_emoji::{self, CustomEmoji};
use caper_client::emoji::{self, Entry};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

/// Monochrome Lucide icon for each standard emoji category, matching web,
/// Apple, Android, and Windows.
fn category_icon(id: &str) -> Icon {
    match id {
        "smileys_people" => Icon::Smile,
        "animals_nature" => Icon::PawPrint,
        "food_drink" => Icon::Utensils,
        "travel_places" => Icon::Plane,
        "activities" => Icon::Trophy,
        "objects" => Icon::Lightbulb,
        "symbols" => Icon::Hash,
        "flags" => Icon::Flag,
        _ => Icon::Smile,
    }
}

/// The picker's own refill, held weakly by the tabs it builds.
type Refill = Option<Weak<dyn Fn()>>;

/// The spaces' category tabs, by category.
type Tabs = Vec<(String, glib::WeakRef<gtk::Button>)>;

/// What a reaction picker adds to the standard emoji.
pub struct Custom {
    /// The message's space, or `None` for a DM / group DM.
    pub space_id: Option<String>,
    /// Opens Add emoji, given the space whose category shows, if one does.
    pub add: Rc<dyn Fn(Option<String>)>,
    /// Semantic custom emoji search (`GET /api/emojis/search`).
    pub search: Rc<dyn Fn(String)>,
}

/// One cell of the grid.
#[derive(Clone)]
enum Choice {
    Standard(&'static Entry),
    Custom(CustomEmoji),
}

impl Choice {
    /// What choosing it reacts with.
    fn emoji(&self) -> String {
        match self {
            Self::Standard(entry) => entry.emoji.clone(),
            Self::Custom(custom) => custom.key(),
        }
    }
}

thread_local! {
    /// The open picker's refill, run when the custom emoji catalog or one
    /// of its pictures arrives.
    static OPEN: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    /// Latest semantic custom emoji search response: `(normalized_query, emoji_ids)`.
    static SEMANTIC: RefCell<(String, Vec<String>)> = const { RefCell::new((String::new(), Vec::new())) };
}

/// The catalog or a picture arrived: an open picker shows it.
pub fn refresh() {
    if let Some(fill) = OPEN.with_borrow(Clone::clone) {
        fill();
    }
}

/// Semantic custom emoji search results arrived for `query`.
pub fn set_semantic_search(query: String, ids: Vec<String>) {
    SEMANTIC.with_borrow_mut(|slot| {
        *slot = (query.trim().to_lowercase(), ids);
    });
    refresh();
}

/// Opens the picker at `anchor`, titled \"Add a reaction\" or, for a
/// composer, \"Insert emoji\". `pick` gets the emoji and whether it adds
/// your reaction (`false`: you had reacted with it, so it comes off).
/// `custom` (reaction pickers only) adds your spaces' emoji.
pub fn show(
    images: &Rc<Images>,
    anchor: &gtk::Widget,
    title: &str,
    mine: HashSet<String>,
    custom: Option<Custom>,
    pick: impl Fn(String, bool) + 'static,
) {
    let popover = gtk::Popover::new();
    popover.add_css_class("emoji-picker");
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.set_size_request(368, 436);

    // Top search-first header on the elevated sheet.
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    head.add_css_class("emoji-head");
    let title_label = label(title, &["picker-title"]);
    title_label.set_xalign(0.0);
    head.append(&title_label);
    let search: gtk::SearchEntry = crate::app::named("GtkSearchEntry", "Search emoji");
    search.add_css_class("emoji-search");
    search.set_placeholder_text(Some("Search emoji"));
    head.append(&search);
    root.append(&head);

    // Recessed grid canvas in the middle.
    let canvas = gtk::Box::new(gtk::Orientation::Vertical, 4);
    canvas.add_css_class("emoji-canvas");
    canvas.set_vexpand(true);

    let section_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    section_row.add_css_class("emoji-section-row");
    let section = label(emoji::CATEGORIES[0].1, &["muted", "small"]);
    section.set_xalign(0.0);
    section.set_hexpand(true);
    section_row.append(&section);
    let inline_add: gtk::Button = named("GtkButton", custom_emoji::TITLE);
    inline_add.add_css_class("flat");
    inline_add.add_css_class("emoji-inline-add");
    let inline_add_line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    inline_add_line.append(&images.icon_image(Icon::Plus, "#8f919c", 13));
    inline_add_line.append(&gtk::Label::new(Some(custom_emoji::TITLE)));
    inline_add.set_child(Some(&inline_add_line));
    inline_add.set_visible(false);
    section_row.append(&inline_add);
    canvas.append(&section_row);

    let empty_box = gtk::Box::new(gtk::Orientation::Vertical, 10);
    empty_box.set_valign(gtk::Align::Center);
    empty_box.set_halign(gtk::Align::Center);
    empty_box.set_vexpand(true);
    empty_box.set_visible(false);
    let empty = label("No results. Try another search.", &["muted", "small"]);
    empty_box.append(&empty);
    let empty_add: gtk::Button = named("GtkButton", custom_emoji::TITLE);
    empty_add.add_css_class("flat");
    empty_add.add_css_class("emoji-inline-add");
    let empty_add_line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    empty_add_line.append(&images.icon_image(Icon::Plus, "#8f919c", 14));
    empty_add_line.append(&gtk::Label::new(Some(custom_emoji::TITLE)));
    empty_add.set_child(Some(&empty_add_line));
    empty_add.set_halign(gtk::Align::Center);
    empty_add.set_visible(false);
    empty_box.append(&empty_add);
    canvas.append(&empty_box);

    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item
            .downcast_ref::<gtk::ListItem>()
            .expect("factory items are list items");
        let cell = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        cell.set_halign(gtk::Align::Center);
        cell.set_valign(gtk::Align::Center);
        cell.set_size_request(30, 30);
        item.set_child(Some(&cell));
    });
    let images_ref = images.clone();
    let mine_ref = Rc::new(mine);
    let mine_bind = mine_ref.clone();
    factory.connect_bind(move |_, item| {
        let item = item
            .downcast_ref::<gtk::ListItem>()
            .expect("factory items are list items");
        let (Some(object), Some(cell)) = (
            item.item().and_downcast::<glib::BoxedAnyObject>(),
            item.child().and_downcast::<gtk::Box>(),
        ) else {
            return;
        };
        while let Some(child) = cell.first_child() {
            crate::animate::stop(&child);
            cell.remove(&child);
        }
        let choice = object.borrow::<Choice>().clone();
        let (shown, name): (gtk::Widget, String) = match &choice {
            Choice::Standard(entry) => {
                let image = gtk::Image::new();
                image.set_pixel_size(30);
                image.set_paintable(images_ref.emoji(entry).as_ref());
                (image.upcast(), entry.name.clone())
            }
            Choice::Custom(custom) => {
                let shown = images_ref.reaction_emoji(&custom.key(), Some(custom), 30, "22pt");
                if let Some(text) = shown.downcast_ref::<gtk::Label>() {
                    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    text.set_max_width_chars(4);
                }
                (shown, custom.label())
            }
        };
        shown.set_tooltip_text(Some(&name));
        if mine_bind.contains(&choice.emoji()) {
            shown.add_css_class("mine");
        }
        cell.append(&shown);
    });
    let grid: gtk::GridView = named("GtkGridView", "Emoji");
    grid.set_model(Some(&gtk::NoSelection::new(Some(store.clone()))));
    grid.set_factory(Some(&factory));
    grid.set_max_columns(8);
    grid.set_min_columns(8);
    grid.set_single_click_activate(true);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&grid)
        .build();
    canvas.append(&scroller);
    root.append(&canvas);

    // Bottom docked category rail: monochrome Lucide icons + space tabs + compact `+`.
    let dock = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    dock.add_css_class("emoji-dock");
    let standard_tabs = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let rail_divider = gtk::Box::new(gtk::Orientation::Vertical, 0);
    rail_divider.add_css_class("emoji-rail-divider");
    rail_divider.set_valign(gtk::Align::Center);
    rail_divider.set_visible(false);
    // Your spaces' categories, after the standard ones.
    let space_tabs = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    let tab_row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    tab_row.append(&standard_tabs);
    tab_row.append(&rail_divider);
    tab_row.append(&space_tabs);
    let tab_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .child(&tab_row)
        .build();
    tab_scroller.add_css_class("emoji-rail");
    dock.append(&tab_scroller);

    let add: gtk::Button = named("GtkButton", custom_emoji::TITLE);
    add.add_css_class("flat");
    add.add_css_class("emoji-add-compact");
    add.set_tooltip_text(Some(custom_emoji::TITLE));
    add.set_child(Some(&images.icon_image(Icon::Plus, "#b9d9a3", 16)));
    add.set_visible(false);
    dock.append(&add);
    root.append(&dock);
    popover.set_child(Some(&root));

    // `smileys_people`…`flags`, or `space:{id}`.
    let category = Rc::new(RefCell::new(emoji::CATEGORIES[0].0.to_owned()));
    let custom_on = custom.is_some();
    let here_space = custom.as_ref().and_then(|c| c.space_id.clone());
    let tab_buttons: Vec<(String, gtk::Button)> = emoji::CATEGORIES
        .iter()
        .map(|(id, name, _)| {
            let button: gtk::Button = named("GtkButton", name);
            button.add_css_class("flat");
            button.add_css_class("emoji-tab");
            button.set_tooltip_text(Some(name));
            button.set_child(Some(&images.icon_image(category_icon(id), "#8f919c", 16)));
            standard_tabs.append(&button);
            ((*id).to_owned(), button)
        })
        .collect();
    // The spaces' tabs as last built: (category, name, icon ready) each.
    let built: Rc<RefCell<Vec<(String, String, bool)>>> = Rc::default();
    let space_buttons: Rc<RefCell<Tabs>> = Rc::default();
    let shown_keys: Rc<RefCell<Vec<String>>> = Rc::default();
    let filling = Rc::new(Cell::new(false));
    let fill: Rc<dyn Fn()> = {
        // The tabs and the search field own this closure, so it holds them
        // weakly: a cycle would keep a closed picker's grid and every emoji
        // it showed.
        let tabs: Vec<(String, glib::WeakRef<gtk::Button>)> = tab_buttons
            .iter()
            .map(|(id, tab)| (id.clone(), tab.downgrade()))
            .collect();
        let (
            store,
            search,
            section,
            empty_box,
            category,
            scroller,
            add_btn,
            inline_add,
            empty_add,
            rail_divider,
        ) = (
            store.clone(),
            search.downgrade(),
            section.clone(),
            empty_box.clone(),
            category.clone(),
            scroller.clone(),
            add.downgrade(),
            inline_add.downgrade(),
            empty_add.downgrade(),
            rail_divider.downgrade(),
        );
        let (images, space_tabs, built, space_buttons, shown_keys, filling) = (
            Rc::downgrade(images),
            space_tabs.downgrade(),
            built.clone(),
            space_buttons.clone(),
            shown_keys.clone(),
            filling.clone(),
        );
        let weak_fill: Rc<RefCell<Refill>> = Rc::default();
        let weak_for_tabs = weak_fill.clone();
        let fill: Rc<dyn Fn()> = Rc::new(move || {
            let (Some(search), Some(images), Some(space_tabs)) =
                (search.upgrade(), images.upgrade(), space_tabs.upgrade())
            else {
                return;
            };
            if filling.replace(true) {
                return;
            }
            let spaces = if custom_on {
                custom_emoji::catalog().unwrap_or_default()
            } else {
                Vec::new()
            };
            let with_emoji = custom_emoji::picker_spaces(&spaces, here_space.as_deref());
            let can_add =
                !custom_emoji::picker_creatable(&spaces, here_space.as_deref()).is_empty();
            if let Some(divider) = rail_divider.upgrade() {
                divider.set_visible(!with_emoji.is_empty());
            }
            // A space whose emoji were all removed falls back to the first category.
            let current = category.borrow().clone();
            let space = with_emoji
                .iter()
                .find(|space| format!("space:{}", space.id) == current)
                .copied();
            if space.is_none() && !tabs.iter().any(|(id, _)| *id == current) {
                emoji::CATEGORIES[0]
                    .0
                    .clone_into(&mut category.borrow_mut());
            }
            let current = category.borrow().clone();
            // Rebuild the space tabs when the spaces (or their icons) change.
            let next: Vec<(String, String, bool)> = with_emoji
                .iter()
                .map(|space| {
                    let avatar = Avatar::new(&space.name, None, &space.icon_asset, &space.icon_url);
                    (
                        format!("space:{}", space.id),
                        space.name.clone(),
                        images.picture_ready(&avatar),
                    )
                })
                .collect();
            if *built.borrow() != next {
                while let Some(child) = space_tabs.first_child() {
                    space_tabs.remove(&child);
                }
                let mut buttons = space_buttons.borrow_mut();
                buttons.clear();
                for space in &with_emoji {
                    let key = format!("space:{}", space.id);
                    let button: gtk::Button = named("GtkButton", &space.name);
                    button.add_css_class("flat");
                    button.add_css_class("emoji-tab");
                    button.set_tooltip_text(Some(&space.name));
                    let tile = AvatarView::new(20, false);
                    tile.set(
                        &images,
                        &Avatar::new(&space.name, None, &space.icon_asset, &space.icon_url),
                    );
                    tile.root.set_halign(gtk::Align::Center);
                    tile.root.set_valign(gtk::Align::Center);
                    button.set_child(Some(&tile.root));
                    let (category, weak, search) =
                        (category.clone(), weak_for_tabs.clone(), search.downgrade());
                    let chosen = key.clone();
                    button.connect_clicked(move |_| {
                        *category.borrow_mut() = chosen.clone();
                        let Some(search) = search.upgrade() else {
                            return;
                        };
                        if search.text().is_empty() {
                            if let Some(fill) = weak.borrow().as_ref().and_then(|w| w.upgrade()) {
                                glib::idle_add_local_once(move || fill());
                            }
                        } else {
                            search.set_text("");
                        }
                    });
                    space_tabs.append(&button);
                    buttons.push((key, button.downgrade()));
                }
                *built.borrow_mut() = next;
            }
            let query = search.text().trim().to_lowercase();
            section.set_label(if !query.is_empty() {
                "Search results"
            } else if let Some(space) = space {
                &space.name
            } else {
                emoji::CATEGORIES
                    .iter()
                    .find(|(id, _, _)| *id == current)
                    .map_or("", |(_, name, _)| name)
            });
            let selected = |key: &str| query.is_empty() && key == current;
            for (id, tab) in &tabs {
                if let Some(tab) = tab.upgrade() {
                    let is_selected = selected(id);
                    if is_selected {
                        tab.add_css_class("selected");
                    } else {
                        tab.remove_css_class("selected");
                    }
                    tab.set_child(Some(&images.icon_image(
                        category_icon(id),
                        if is_selected { "#f4f4f6" } else { "#8f919c" },
                        16,
                    )));
                }
            }
            for (key, tab) in space_buttons.borrow().iter() {
                if let Some(tab) = tab.upgrade() {
                    if selected(key) {
                        tab.add_css_class("selected");
                    } else {
                        tab.remove_css_class("selected");
                    }
                }
            }
            let choices: Vec<Choice> = if !query.is_empty() {
                let semantic_ids =
                    SEMANTIC.with_borrow(
                        |(q, ids)| {
                            if *q == query { ids.clone() } else { Vec::new() }
                        },
                    );
                let usable: Vec<custom_emoji::EmojiSpace> =
                    with_emoji.iter().map(|s| (*s).clone()).collect();
                custom_emoji::search_with_semantic(&usable, &query, &semantic_ids)
                    .into_iter()
                    .cloned()
                    .map(Choice::Custom)
                    .chain(
                        emoji::picker_choices("", &query)
                            .iter()
                            .map(|entry| Choice::Standard(entry)),
                    )
                    .collect()
            } else if let Some(space) = space {
                space.emojis.iter().cloned().map(Choice::Custom).collect()
            } else {
                emoji::picker_choices(&current, "")
                    .iter()
                    .map(|entry| Choice::Standard(entry))
                    .collect()
            };
            let keys: Vec<String> = choices.iter().map(Choice::emoji).collect();
            if *shown_keys.borrow() == keys {
                // The same emoji: draw again (a picture arrived) where they are.
                store.items_changed(0, store.n_items(), store.n_items());
            } else {
                let objects: Vec<glib::BoxedAnyObject> =
                    choices.into_iter().map(glib::BoxedAnyObject::new).collect();
                store.splice(0, store.n_items(), &objects);
                scroller.vadjustment().set_value(0.0);
                *shown_keys.borrow_mut() = keys;
            }
            let is_empty = store.n_items() == 0;
            empty_box.set_visible(is_empty);
            scroller.set_visible(!is_empty);
            if let Some(add) = add_btn.upgrade() {
                add.set_visible(can_add);
            }
            if let Some(inline) = inline_add.upgrade() {
                inline.set_visible(can_add && query.is_empty() && space.is_some());
            }
            if let Some(empty_btn) = empty_add.upgrade() {
                empty_btn.set_visible(can_add && is_empty);
            }
            filling.set(false);
        });
        *weak_fill.borrow_mut() = Some(Rc::downgrade(&fill));
        fill
    };
    for (id, tab) in &tab_buttons {
        let (fill, category, search, id) = (
            Rc::downgrade(&fill),
            category.clone(),
            search.clone(),
            id.clone(),
        );
        tab.connect_clicked(move |_| {
            *category.borrow_mut() = id.clone();
            if search.text().is_empty() {
                if let Some(fill) = fill.upgrade() {
                    fill();
                }
            } else {
                search.set_text("");
            }
        });
    }
    let semantic_cb = custom.as_ref().map(|c| c.search.clone());
    let semantic_timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    let refill = Rc::downgrade(&fill);
    let timer_for_search = semantic_timer.clone();
    search.connect_search_changed(move |entry| {
        if let Some(id) = timer_for_search.borrow_mut().take() {
            id.remove();
        }
        let q = entry.text().trim().to_lowercase();
        if q.chars().count() < 2 {
            SEMANTIC.with_borrow_mut(|slot| *slot = (String::new(), Vec::new()));
        } else if let Some(cb) = semantic_cb.clone() {
            let timer_ref = timer_for_search.clone();
            let id =
                glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                    *timer_ref.borrow_mut() = None;
                    let has_custom = custom_emoji::catalog()
                        .is_some_and(|spaces| spaces.iter().any(|s| !s.emojis.is_empty()));
                    if has_custom {
                        (cb)(q);
                    }
                });
            *timer_for_search.borrow_mut() = Some(id);
        }
        if let Some(fill) = refill.upgrade() {
            fill();
        }
    });
    // The field takes Escape for itself: the first clears the search, the
    // next closes the picker, so the keyboard can always leave.
    let closing = popover.downgrade();
    search.connect_stop_search(move |search| {
        if search.text().is_empty() {
            if let Some(popover) = closing.upgrade() {
                popover.popdown();
            }
        } else {
            search.set_text("");
        }
    });
    if let Some(custom) = custom {
        let add_handler = Rc::new({
            let (popover, category, open_add) = (popover.downgrade(), category.clone(), custom.add);
            move || {
                let current = category.borrow().clone();
                let shown = current.strip_prefix("space:").map(str::to_owned);
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                (open_add)(shown);
            }
        });
        for btn in [&add, &inline_add, &empty_add] {
            let handler = add_handler.clone();
            btn.connect_clicked(move |_| handler());
        }
    }
    let (popover_ref, pick) = (popover.downgrade(), Rc::new(pick));
    let activate = move |position: u32| {
        let Some(choice) = store
            .item(position)
            .and_downcast::<glib::BoxedAnyObject>()
            .map(|object| object.borrow::<Choice>().clone())
        else {
            return;
        };
        let emoji = choice.emoji();
        let active = !mine_ref.contains(&emoji);
        pick(emoji, active);
        if let Some(popover) = popover_ref.upgrade() {
            popover.popdown();
        }
    };
    grid.connect_activate(move |_, position| activate(position));
    fill();
    // The picker holds its own refill while open; the hook lets the
    // catalog and pictures reach it.
    let keep = fill.clone();
    let images_close = images.clone();
    OPEN.with_borrow_mut(|open| *open = Some(fill.clone()));
    popover.connect_closed(move |_| {
        if let Some(id) = semantic_timer.borrow_mut().take() {
            id.remove();
        }
        SEMANTIC.with_borrow_mut(|slot| *slot = (String::new(), Vec::new()));
        OPEN.with_borrow_mut(|open| {
            if open.as_ref().is_some_and(|open| Rc::ptr_eq(open, &keep)) {
                *open = None;
            }
        });
        let images_trim = images_close.clone();
        glib::idle_add_local_once(move || images_trim.trim_emoji());
    });
    crate::app::popup(&popover, anchor);
    search.grab_focus();
}
