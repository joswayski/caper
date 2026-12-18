//! "3 unread messages" over the top of the message list
//! (`caper_client::unread_banner`), as web's banner: shown while the
//! visit's "New messages" divider lies wholly above the viewport, or while
//! the unread messages are still in older history. "Jump to unread" brings
//! the divider to the top ("Load unread" loads the next older page first);
//! "Mark as read" drops the divider and marks the channel read. Either
//! dismisses it for that divider. A child of `app`.

use super::App;
use caper_client::unread_banner::{self, Key, Unread};
use gtk::prelude::*;
use std::rc::Rc;

impl App {
    /// After a scroll, a change in the list's height or rows, or a page
    /// starting or finishing loading.
    pub(super) fn sync_unread_banner(&self) {
        let Ok(state) = self.state.try_borrow() else {
            return;
        };
        if state.page() != super::Page::Chat
            || state.feedback_open
            || state.visiting().is_some()
            || state.open_request().is_some()
            || state.has_newer
        {
            drop(state);
            self.ui.unread.show(None);
            return;
        }
        let divider = state.rows.iter().position(|row| row.unread);
        if divider.is_none() && state.unread_boundary.is_none() {
            drop(state);
            self.ui.unread.show(None);
            return;
        }
        let channel = state.channel.clone().unwrap_or_default();
        let oldest_seq = state
            .timeline
            .messages()
            .next()
            .and_then(|message| message.seq.parse::<u64>().ok());
        let banner = unread_banner::banner(
            Unread {
                divider: divider.map(|index| (state.rows[index].id.as_str(), Some(index))),
                rows: state.rows.len(),
                above: divider.is_some_and(|index| self.divider_above(index, state.rows.len())),
                snapshot: state
                    .unread_boundary
                    .filter(|(read, _, _)| {
                        state.direct.is_none()
                            && !state.marked_here()
                            && oldest_seq.is_none_or(|oldest| oldest > read.saturating_add(1))
                    })
                    .map(|(read, _, count)| (read, count)),
                has_more: state.has_more,
                loading_older: state.loading_older,
            },
            state
                .unread_dismissed
                .as_ref()
                .filter(|(dismissed, _)| *dismissed == channel)
                .map(|(_, key)| key),
        );
        drop(state);
        self.ui.unread.show(banner);
    }

    /// Whether the divider's row (`index` of `rows`) lies wholly above the
    /// viewport: from its widget when the list has built it, otherwise from
    /// the list's average row height (it is then well away from the view).
    fn divider_above(&self, index: usize, rows: usize) -> bool {
        let list = &self.ui.list;
        let mut child = list.view.first_child();
        while let Some(row) = child {
            if row
                .first_child()
                .is_some_and(|root| root.has_css_class("unread-start"))
            {
                return row
                    .compute_bounds(&list.view)
                    .is_some_and(|bounds| bounds.y() + bounds.height() <= 0.0);
            }
            child = row.next_sibling();
        }
        let adjustment = list.scroller.vadjustment();
        adjustment.upper() > 0.0
            && (adjustment.value() * rows as f64 / adjustment.upper()) as usize > index
    }

    /// The banner's dismissal for the open channel.
    fn dismiss_unread_banner(&self, key: Key) {
        let mut state = self.state.borrow_mut();
        let channel = state.channel.clone().unwrap_or_default();
        state.unread_dismissed = Some((channel, key));
    }

    /// "Jump to unread": the divider to the top of the list, or "Load
    /// unread": the next older page, after which the banner offers the
    /// jump once the divider has loaded.
    pub(super) fn jump_to_unread(self: &Rc<Self>) {
        let Some(banner) = self.ui.unread.state() else {
            return;
        };
        let Some(index) = banner.target else {
            self.load_older();
            self.sync_unread_banner();
            return;
        };
        self.dismiss_unread_banner(banner.key);
        self.sync_unread_banner();
        self.follow.set(false);
        // Above the viewport, scrolling it into view brings it to the top.
        let _ = self.ui.list.view.activate_action(
            "list.scroll-to-item",
            Some(&u32::try_from(index).unwrap_or_default().to_variant()),
        );
        self.ui.list.view.grab_focus();
    }

    /// "Mark as read": no divider, and the channel read through its newest
    /// message, wherever the reader is.
    pub(in crate::app) fn mark_unread_read(self: &Rc<Self>) {
        let Some(banner) = self.ui.unread.state() else {
            return;
        };
        self.dismiss_unread_banner(banner.key);
        {
            let mut state = self.state.borrow_mut();
            if state.marked_here() {
                state.marked = None;
            }
            state.unread_visit_pending = false;
            state.unread_boundary = None;
            self.mark_read(&mut state);
            self.clear_open_unread(&mut state);
            state.layout += 1;
        }
        self.ui.list.view.grab_focus();
        self.render();
    }
}
