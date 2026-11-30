//! A large space's member list, one page at a time like Discord's lazy
//! member list (web's `MemberPresence`). `GET /api/spaces/{id}` lists the
//! first page and `memberCount`; when that count is larger the list is
//! paged: later pages load as the list reaches its end (or from "Show more
//! members"), and search asks the server instead of filtering what loaded.
//!
//! The space's `allMembers` presence covers only the first page. Members
//! from later pages (or a search) are watched by id, in subscriptions of
//! `PRESENCE_CHUNK`, at most `EXTRA_WATCHED` of them: a gateway connection
//! allows 32 subscriptions and closes past that. The desktop's conversation
//! socket holds chat, the first page's presence and up to 24 voice channels
//! (`gateway::MAX_MEDIA_CHANNELS`), which leaves room for these 4; the
//! account feed carries `profiles` on its own socket. Loaded members past
//! them list under "More members" without a status.
//!
//! Small spaces (and old servers, which send no count) behave as before:
//! nothing here applies.

use crate::model::{Member, MemberPage, Presence, SpaceDetail};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Members watched by id in one presence subscription (the gateway's most).
pub const PRESENCE_CHUNK: usize = 100;
/// Members past the first page that get live status: 4 subscriptions.
pub const EXTRA_WATCHED: usize = 400;
/// How long typing pauses before a paged space's search asks the server.
pub const SEARCH_DELAY: Duration = Duration::from_millis(250);
/// The control at the end of a paged list, and its label while loading.
pub const SHOW_MORE: &str = "Show more members";
pub const LOADING: &str = "Loading members…";
/// A paged search the server hasn't answered yet.
pub const SEARCHING: &str = "Searching…";
/// The group of loaded members past `EXTRA_WATCHED`, without a status.
pub const MORE_MEMBERS: &str = "More members";

/// Whether the space payload lists only the first page of a larger space.
pub fn paged(detail: &SpaceDetail) -> bool {
    !detail.space.demo
        && detail
            .member_count
            .is_some_and(|count| count > detail.members.len() as i64)
}

/// The member list header's count: everyone in the space, or the listed
/// members on old servers.
pub fn count(detail: &SpaceDetail) -> usize {
    detail
        .member_count
        .map_or(detail.members.len(), |count| count.max(0) as usize)
}

/// How a member search is sent and matched: trimmed and lowercase.
pub fn search_key(query: &str) -> String {
    query.trim().to_lowercase()
}

/// Where a listed member's status comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The space's `allMembers` presence.
    FirstPage,
    /// A subscription by id (`MemberPages::statuses`).
    Watched,
    /// Nothing: listed under "More members".
    Unwatched,
}

/// A paged space's members past the first page, the next page's cursor,
/// the last search the server was asked and its answer, and the live
/// statuses of the members watched by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberPages {
    pub space: String,
    /// Members from later pages, in server order, never repeating the
    /// first page's or each other.
    pub extra: Vec<Member>,
    /// The next page's `after`; `None` once everyone loaded.
    pub next: Option<String>,
    /// A page is loading.
    pub loading: bool,
    /// The search (`search_key`) asked last; empty without one.
    query: String,
    /// The server's answer to `query`; `None` while it searches.
    found: Option<Vec<Member>>,
    /// Watched members' statuses ("online", "idle", "offline").
    pub statuses: HashMap<String, String>,
}

impl MemberPages {
    /// A paged space's start: the next page follows the first page's last
    /// username. `None` for a small space.
    pub fn start(detail: &SpaceDetail) -> Option<Self> {
        paged(detail).then(|| Self {
            space: detail.space.id.clone(),
            next: detail.members.last().map(|member| member.username.clone()),
            ..Self::default()
        })
    }

    /// Keeps `pages` while they belong to `detail`'s space and it is still
    /// paged, else starts again (`None` for small spaces and without a
    /// space). Whether anything changed.
    pub fn follow(pages: &mut Option<Self>, detail: Option<&SpaceDetail>) -> bool {
        let keep = match (pages.as_ref(), detail) {
            (Some(pages), Some(detail)) => pages.space == detail.space.id && paged(detail),
            _ => false,
        };
        if keep {
            return false;
        }
        let next = detail.and_then(Self::start);
        let changed = *pages != next;
        *pages = next;
        changed
    }

    /// Starts loading the next page: its `after`, unless one is loading or
    /// everyone loaded.
    pub fn load_more(&mut self) -> Option<String> {
        let after = self.next.clone().filter(|_| !self.loading)?;
        self.loading = true;
        Some(after)
    }

    /// A page asked for after `after` answered. New members only are added,
    /// and the cursor moves on; a failure lets it be asked again. An answer
    /// for another cursor (a stale one) changes nothing. Whether anything
    /// changed.
    pub fn page_loaded(
        &mut self,
        first_page: &[Member],
        after: &str,
        result: Result<MemberPage, String>,
    ) -> bool {
        if !self.loading || self.next.as_deref() != Some(after) {
            return false;
        }
        self.loading = false;
        if let Ok(page) = result {
            let mut known: HashSet<String> = first_page
                .iter()
                .chain(&self.extra)
                .map(|member| member.id.clone())
                .collect();
            self.extra.extend(
                page.members
                    .into_iter()
                    .filter(|member| known.insert(member.id.clone())),
            );
            self.next = page.next;
        }
        true
    }

    /// The search to send for `query` once typing pauses (`SEARCH_DELAY`):
    /// its key, unless it was already asked. An empty one clears the last.
    pub fn search(&mut self, query: &str) -> Option<String> {
        let key = search_key(query);
        if key == self.query {
            return None;
        }
        self.query = key.clone();
        self.found = None;
        (!key.is_empty()).then_some(key)
    }

    /// The server answered search `query`; a failure finds nobody. An
    /// answer to an older search changes nothing. Whether anything changed.
    pub fn search_answered(&mut self, query: &str, result: Result<MemberPage, String>) -> bool {
        if query.is_empty() || query != self.query {
            return false;
        }
        self.found = Some(result.map(|page| page.members).unwrap_or_default());
        true
    }

    /// The server's answer to `query`, or `None` while it searches (or it
    /// was never asked).
    pub fn results(&self, query: &str) -> Option<&[Member]> {
        self.found
            .as_deref()
            .filter(|_| !self.query.is_empty() && self.query == search_key(query))
    }

    /// Who gets live status by id while the list shows `query`: the
    /// search's results once the server answers, otherwise (and until
    /// then) the later pages; outside
    /// the first page and at most `EXTRA_WATCHED`, in order (so appending a
    /// page keeps the earlier subscriptions).
    pub fn watched(&self, first_page: &[Member], query: &str) -> Vec<String> {
        let first: HashSet<&str> = first_page.iter().map(|member| member.id.as_str()).collect();
        let listed = self.results(query).unwrap_or(&self.extra);
        let mut seen = HashSet::new();
        listed
            .iter()
            .map(|member| member.id.as_str())
            .filter(|id| !first.contains(id) && seen.insert(*id))
            .take(EXTRA_WATCHED)
            .map(str::to_owned)
            .collect()
    }

    /// Everyone loaded past the first page: later pages, then the last
    /// search's results (profile cards look people up here too).
    pub fn known(&self) -> impl Iterator<Item = &Member> {
        self.extra.iter().chain(self.found.iter().flatten())
    }

    /// A snapshot from a subscription by id.
    pub fn presence(&mut self, members: Vec<Presence>) {
        self.statuses.extend(
            members
                .into_iter()
                .map(|presence| (presence.user_id, presence.status)),
        );
    }
}

/// Where `id`'s status comes from, given the first page and `watched`.
pub fn source(first_page: &[Member], watched: &[String], id: &str) -> Source {
    if first_page.iter().any(|member| member.id == id) {
        Source::FirstPage
    } else if watched.iter().any(|watched| watched == id) {
        Source::Watched
    } else {
        Source::Unwatched
    }
}

/// The members the list shows for `query`: the server's results when
/// paged and searching (`None` while it answers, shown as "Searching…"),
/// otherwise everything loaded, filtered by display name or username as
/// before.
pub fn shown<'a>(
    detail: &'a SpaceDetail,
    pages: Option<&'a MemberPages>,
    query: &str,
) -> Option<Vec<&'a Member>> {
    let filter = search_key(query);
    if let Some(pages) = pages.filter(|_| !filter.is_empty()) {
        return pages.results(query).map(|found| found.iter().collect());
    }
    let extra = pages.map_or(&[][..], |pages| &pages.extra[..]);
    Some(
        detail
            .members
            .iter()
            .chain(extra)
            .filter(|member| {
                filter.is_empty()
                    || member.display_name.to_lowercase().contains(&filter)
                    || member.username.to_lowercase().contains(&filter)
            })
            .collect(),
    )
}

/// The watched ids in subscriptions of at most `PRESENCE_CHUNK`.
pub fn chunks(ids: &[String]) -> Vec<Vec<String>> {
    ids[..ids.len().min(EXTRA_WATCHED)]
        .chunks(PRESENCE_CHUNK)
        .map(<[String]>::to_vec)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str) -> Member {
        serde_json::from_value(serde_json::json!({
            "id": format!("id-{name}"), "username": name, "displayName": name.to_uppercase(),
            "owner": false
        }))
        .unwrap()
    }

    fn detail(members: &[&str], count: Option<i64>) -> SpaceDetail {
        serde_json::from_value(serde_json::json!({
            "space": {"id": "space", "name": "Space", "ownerId": "owner", "inviter": null},
            "channels": [],
            "members": members.iter().map(|name| member(name)).map(|m| serde_json::json!({
                "id": m.id, "username": m.username, "displayName": m.display_name, "owner": false
            })).collect::<Vec<_>>(),
            "memberCount": count,
        }))
        .unwrap()
    }

    fn page(names: &[&str], next: Option<&str>) -> MemberPage {
        MemberPage {
            members: names.iter().map(|name| member(name)).collect(),
            next: next.map(str::to_owned),
            member_count: Some(500),
        }
    }

    #[test]
    fn only_a_larger_count_pages_the_list() {
        // Old servers send no count; a count the first page covers is small.
        assert!(!paged(&detail(&["ana", "ben"], None)));
        assert!(!paged(&detail(&["ana", "ben"], Some(2))));
        assert!(MemberPages::start(&detail(&["ana", "ben"], Some(2))).is_none());
        assert_eq!(count(&detail(&["ana", "ben"], None)), 2);
        let large = detail(&["ana", "ben"], Some(500));
        assert!(paged(&large));
        assert_eq!(count(&large), 500);
        let pages = MemberPages::start(&large).unwrap();
        assert_eq!(pages.next.as_deref(), Some("ben"));
        // The demo space never pages.
        let mut demo = large.clone();
        demo.space.demo = true;
        assert!(!paged(&demo));
    }

    #[test]
    fn pages_append_new_members_and_follow_the_cursor() {
        let large = detail(&["ana", "ben"], Some(500));
        let mut pages = MemberPages::start(&large).unwrap();
        assert_eq!(pages.load_more().as_deref(), Some("ben"));
        // One page at a time.
        assert_eq!(pages.load_more(), None);
        // A stale cursor's answer changes nothing.
        assert!(!pages.page_loaded(&large.members, "zed", Ok(page(&["x"], None))));
        assert!(pages.page_loaded(
            &large.members,
            "ben",
            Ok(page(&["ben", "cara", "dan", "cara"], Some("dan")))
        ));
        let names: Vec<&str> = pages.extra.iter().map(|m| m.username.as_str()).collect();
        assert_eq!(names, ["cara", "dan"]);
        assert!(!pages.loading);
        // A failure can be asked again from the same place.
        assert_eq!(pages.load_more().as_deref(), Some("dan"));
        assert!(pages.page_loaded(&large.members, "dan", Err("offline".into())));
        assert_eq!(pages.load_more().as_deref(), Some("dan"));
        assert!(pages.page_loaded(&large.members, "dan", Ok(page(&["eve"], None))));
        assert_eq!(pages.load_more(), None, "everyone loaded");
        let all: Vec<&str> = shown(&large, Some(&pages), "")
            .unwrap()
            .iter()
            .map(|m| m.username.as_str())
            .collect();
        assert_eq!(all, ["ana", "ben", "cara", "dan", "eve"]);
    }

    #[test]
    fn following_keeps_the_same_paged_space_and_drops_the_rest() {
        let large = detail(&["ana", "ben"], Some(500));
        let mut pages = MemberPages::start(&large);
        pages.as_mut().unwrap().extra.push(member("cara"));
        assert!(!MemberPages::follow(&mut pages, Some(&large)));
        assert_eq!(pages.as_ref().unwrap().extra.len(), 1);
        let mut other = large.clone();
        other.space.id = "other".into();
        assert!(MemberPages::follow(&mut pages, Some(&other)));
        assert_eq!(pages.as_ref().unwrap().space, "other");
        assert!(pages.as_ref().unwrap().extra.is_empty());
        assert!(MemberPages::follow(
            &mut pages,
            Some(&detail(&["ana"], Some(1)))
        ));
        assert!(pages.is_none());
        assert!(!MemberPages::follow(&mut pages, None));
    }

    #[test]
    fn a_paged_search_asks_the_server_and_waits_for_its_answer() {
        let large = detail(&["ana", "ben"], Some(500));
        let mut pages = MemberPages::start(&large).unwrap();
        assert_eq!(pages.search("  Ca "), Some("ca".into()));
        // The same search isn't sent twice.
        assert_eq!(pages.search("ca"), None);
        // Searching…
        assert_eq!(shown(&large, Some(&pages), "ca"), None);
        assert!(pages.search_answered("ca", Ok(page(&["cara", "carl"], None))));
        let found: Vec<&str> = shown(&large, Some(&pages), "CA")
            .unwrap()
            .iter()
            .map(|m| m.username.as_str())
            .collect();
        assert_eq!(found, ["cara", "carl"]);
        // A newer search hides the old answer, which can't overwrite it.
        assert_eq!(pages.search("car"), Some("car".into()));
        assert!(!pages.search_answered("ca", Ok(page(&["x"], None))));
        assert_eq!(shown(&large, Some(&pages), "car"), None);
        // A failure finds nobody.
        assert!(pages.search_answered("car", Err("offline".into())));
        assert_eq!(shown(&large, Some(&pages), "car"), Some(Vec::new()));
        // Clearing it shows everything loaded again.
        assert_eq!(pages.search(""), None);
        assert_eq!(shown(&large, Some(&pages), "").unwrap().len(), 2);
    }

    #[test]
    fn small_spaces_filter_what_they_list() {
        let small = detail(&["ana", "ben"], Some(2));
        let found: Vec<&str> = shown(&small, None, " AN")
            .unwrap()
            .iter()
            .map(|m| m.username.as_str())
            .collect();
        assert_eq!(found, ["ana"]);
    }

    #[test]
    fn at_most_four_hundred_extra_members_are_watched_in_chunks_of_a_hundred() {
        let large = detail(&["ana", "ben"], Some(1_000));
        let mut pages = MemberPages::start(&large).unwrap();
        pages.extra.push(member("ben"));
        for k in 0..450 {
            pages.extra.push(member(&format!("m{k:03}")));
        }
        let watched = pages.watched(&large.members, "");
        assert_eq!(watched.len(), EXTRA_WATCHED);
        assert_eq!(
            watched[0], "id-m000",
            "first page members are covered already"
        );
        assert_eq!(watched[399], "id-m399");
        assert_eq!(
            source(&large.members, &watched, "id-ana"),
            Source::FirstPage
        );
        assert_eq!(source(&large.members, &watched, "id-m010"), Source::Watched);
        assert_eq!(
            source(&large.members, &watched, "id-m420"),
            Source::Unwatched
        );
        let chunks = chunks(&watched);
        assert_eq!(chunks.len(), 4);
        assert!(chunks.iter().all(|chunk| chunk.len() == PRESENCE_CHUNK));
        assert_eq!(super::chunks(&[]), Vec::<Vec<String>>::new());
        // A search watches its results once they come, the pages until then.
        pages.search("zo");
        assert_eq!(pages.watched(&large.members, "zo"), watched);
        pages.search_answered("zo", Ok(page(&["ana", "zoe"], None)));
        assert_eq!(pages.watched(&large.members, "zo"), ["id-zoe"]);
        pages.presence(vec![Presence {
            user_id: "id-zoe".into(),
            status: "idle".into(),
        }]);
        assert_eq!(pages.statuses["id-zoe"], "idle");
    }
}
