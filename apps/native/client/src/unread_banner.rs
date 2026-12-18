//! "3 unread messages", as web's banner: a strip across the top of the
//! message list while the visit's first unread message (the one under "New
//! messages") lies wholly above the viewport, or while it is still in older
//! history that has not loaded. Its primary button jumps to the divider
//! ("Jump to unread") or loads the next older page ("Load unread", reading
//! "Loading…" and disabled while a page loads); "Mark as read" drops the
//! divider and marks the conversation read through its newest message. Either
//! dismisses it for that divider. The clients own the widget and its
//! scrolling; this is its state and text.

/// The jump button once the divider's message is loaded.
pub const JUMP: &str = "Jump to unread";
/// The jump button while the unread messages are in older history.
pub const LOAD: &str = "Load unread";
/// The jump button while that older page loads.
pub const LOADING: &str = "Loading…";
/// The dismiss button.
pub const MARK_READ: &str = "Mark as read";
/// The banner's accessible name, and its label without a count.
pub const NAME: &str = "Unread messages";

/// Which unread messages a banner is about, so dismissing it keeps it away
/// until a different divider comes: the divider's message, or the visit's
/// read sequence while the unread messages are still in older history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Divider(String),
    Older(u64),
}

/// What the banner shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub key: Key,
    /// The divider's row, which "Jump to unread" scrolls to the top; `None`
    /// while it is in older history ("Load unread").
    pub target: Option<usize>,
    /// The unread messages it counts (0 reads "Unread messages").
    pub count: u64,
    /// An older page is loading.
    pub loading: bool,
}

/// The visit's unread state, for [`banner`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Unread<'a> {
    /// The message "New messages" sits above, and its row among the list's
    /// `rows` message rows when it is loaded.
    pub divider: Option<(&'a str, Option<usize>)>,
    pub rows: usize,
    /// The divider's row lies wholly above the viewport.
    pub above: bool,
    /// The visit's snapshot while the channel had unread messages: its read
    /// sequence and unread count.
    pub snapshot: Option<(u64, u64)>,
    /// Older history exists, and a page of it is loading.
    pub has_more: bool,
    pub loading_older: bool,
}

/// The banner for `unread`, unless there is none or `dismissed` names it.
pub fn banner(unread: Unread, dismissed: Option<&Key>) -> Option<Banner> {
    let index = unread.divider.and_then(|(_, index)| index);
    // The unread messages start in history that has not loaded yet.
    let older = index
        .is_none()
        .then_some(unread.snapshot)
        .flatten()
        .filter(|_| unread.has_more);
    let key = match (unread.divider, older) {
        (Some((id, _)), _) => Key::Divider(id.to_owned()),
        (None, Some((read, _))) => Key::Older(read),
        (None, None) => return None,
    };
    if dismissed == Some(&key) {
        return None;
    }
    let count = match index {
        Some(index) if unread.above => unread.rows.saturating_sub(index) as u64,
        Some(_) => return None,
        None => older?.1,
    };
    Some(Banner {
        key,
        target: index,
        count,
        loading: unread.loading_older,
    })
}

impl Banner {
    /// "3 unread messages", "1 unread message" or "Unread messages".
    pub fn text(&self) -> String {
        match self.count {
            0 => NAME.into(),
            1 => "1 unread message".into(),
            count => format!("{count} unread messages"),
        }
    }

    /// The primary button's text.
    pub fn button(&self) -> &'static str {
        match (self.target, self.loading) {
            (Some(_), _) => JUMP,
            (None, true) => LOADING,
            (None, false) => LOAD,
        }
    }

    /// Whether the primary button can be pressed: not while a page loads.
    pub fn enabled(&self) -> bool {
        self.target.is_some() || !self.loading
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(above: bool) -> Unread<'static> {
        Unread {
            divider: Some(("m7", Some(7))),
            rows: 10,
            above,
            snapshot: Some((40, 3)),
            has_more: true,
            loading_older: false,
        }
    }

    #[test]
    fn shows_only_once_the_divider_scrolls_above_the_viewport() {
        assert_eq!(banner(loaded(false), None), None);
        let shown = banner(loaded(true), None).unwrap();
        assert_eq!(shown.key, Key::Divider("m7".into()));
        assert_eq!(shown.target, Some(7));
        // Counted from the divider's row to the end, as web's list.
        assert_eq!(shown.count, 3);
        assert_eq!(shown.text(), "3 unread messages");
        assert_eq!(shown.button(), "Jump to unread");
        assert!(shown.enabled());
    }

    #[test]
    fn counts_one_message_and_reads_unread_messages_without_a_count() {
        let one = Unread {
            divider: Some(("m9", Some(9))),
            ..loaded(true)
        };
        assert_eq!(banner(one, None).unwrap().text(), "1 unread message");
        let none = Unread {
            divider: None,
            snapshot: Some((40, 0)),
            ..loaded(false)
        };
        assert_eq!(banner(none, None).unwrap().text(), "Unread messages");
    }

    #[test]
    fn loads_older_history_while_the_divider_is_not_loaded() {
        let older = Unread {
            divider: None,
            snapshot: Some((40, 120)),
            ..loaded(false)
        };
        let shown = banner(older, None).unwrap();
        assert_eq!(shown.key, Key::Older(40));
        assert_eq!(shown.target, None);
        assert_eq!(shown.text(), "120 unread messages");
        assert_eq!(shown.button(), "Load unread");
        assert!(shown.enabled());
        let loading = banner(
            Unread {
                loading_older: true,
                ..older
            },
            None,
        )
        .unwrap();
        assert_eq!(loading.button(), "Loading…");
        assert!(!loading.enabled());
        // With every page loaded there is nothing older to load.
        let all = Unread {
            has_more: false,
            ..older
        };
        assert_eq!(banner(all, None), None);
        // Nor without a snapshot of unread messages.
        let read = Unread {
            snapshot: None,
            ..older
        };
        assert_eq!(banner(read, None), None);
    }

    #[test]
    fn a_marked_message_off_the_loaded_rows_keeps_its_own_key_and_no_banner() {
        // As web: the divider's message is named but not among the rows.
        let gone = Unread {
            divider: Some(("m3", None)),
            ..loaded(true)
        };
        let shown = banner(gone, None).unwrap();
        assert_eq!(shown.key, Key::Divider("m3".into()));
        assert_eq!(shown.button(), "Load unread");
        let all = Unread {
            has_more: false,
            ..gone
        };
        assert_eq!(banner(all, None), None);
    }

    #[test]
    fn dismissing_hides_it_until_a_different_divider() {
        let key = Key::Divider("m7".into());
        assert_eq!(banner(loaded(true), Some(&key)), None);
        let other = Unread {
            divider: Some(("m8", Some(8))),
            ..loaded(true)
        };
        assert!(banner(other, Some(&key)).is_some());
        // Dismissed while older, it comes back once the divider loads.
        let older = Key::Older(40);
        assert!(banner(loaded(true), Some(&older)).is_some());
    }
}
