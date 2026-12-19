use crate::attachments::FreshUrl;
use crate::compress::Compression;
use crate::invites::{InviteLink, InviteLinks, InvitePreview, JoinedInvite};
use crate::model::{
    Account, Blocks, Channel, ChatSession, DirectConversation, DirectConversations, History,
    Member, Members, Message, NotificationLevel, NotificationOverride, NotificationSettings,
    OfficialSpace, People, Person, PresenceChoice, Privacy, ReactionUpdate, Reactors, Space,
    SpaceDetail, Spaces, TypingStatus,
};
use crate::notifications::{Change, Scope};
use crate::uploads::UploadError;
use reqwest::blocking::{Client, Response};
use reqwest::{Method, StatusCode, redirect::Policy};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

#[derive(Clone)]
pub struct Api {
    base: Url,
    client: Client,
    /// Optional per-instance override for CDN downloads (used by tests with a
    /// shorter stall timeout); production shares [`shared_media_client`] lazily
    /// so startup doesn't spin up redundant reqwest runtimes and TLS pools.
    media: Option<Client>,
    /// Presigned storage uploads: built lazily on first upload so idle
    /// sessions don't spin up a dedicated reqwest runtime/TLS pool.
    upload: Arc<std::sync::OnceLock<Client>>,
    /// The signed-in chat capability and the account token that minted it. It
    /// is bound to the account session, not a conversation, so navigation
    /// reuses it (like web and mobile) until the server refuses it or the
    /// profile (and so its author name) changes.
    chat_session: Arc<Mutex<Option<(String, ChatSession)>>>,
}

#[derive(Debug)]
pub struct ApiError {
    pub status: Option<StatusCode>,
    pub message: String,
    /// Remaining sign-in code attempts, when the server reports them.
    pub attempts_remaining: Option<u64>,
    /// A 429's wait before trying again: the body's `retryAfterSeconds`, or
    /// the `Retry-After` header.
    pub retry_after_seconds: Option<u64>,
    /// The server's machine-readable `code`, such as `dm_blocked`.
    pub code: Option<String>,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Api {
    pub fn new(base: &str) -> Result<Self, String> {
        let mut base = Url::parse(base).map_err(|_| "CAPER_API_URL is not a valid URL")?;
        if !base.username().is_empty() || base.password().is_some() {
            return Err("Caper API URLs cannot contain credentials.".into());
        }
        // `host_str` keeps an IPv6 address's brackets.
        let local = matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if base.scheme() != "https" && !(base.scheme() == "http" && local) {
            return Err("Caper requires HTTPS (plain HTTP is allowed only on loopback).".into());
        }
        base.set_path("/");
        base.set_query(None);
        base.set_fragment(None);
        crate::init_tls();
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(30))
            .redirect(Policy::none())
            .user_agent(concat!("Caper-Desktop/", env!("CARGO_PKG_VERSION")))
            .default_headers(client_label())
            .build()
            .map_err(|_| "Could not initialize secure networking")?;
        Ok(Self {
            base,
            client,
            media: None,
            upload: Arc::new(std::sync::OnceLock::new()),
            chat_session: Arc::new(Mutex::new(None)),
        })
    }

    pub fn base(&self) -> &Url {
        &self.base
    }

    /// Public, bounded metadata for the client that is actually running; no
    /// account or chat capability is attached to this request.
    pub fn whats_new(&self) -> Result<crate::whats_new::Snapshot, String> {
        use crate::whats_new::{MAX_BYTES, PLATFORM, REVISION, Snapshot};
        use std::io::Read;
        let response = self
            .raw(
                Method::GET,
                &format!("api/whats-new?platform={PLATFORM}&revision={REVISION}"),
                None,
                None,
                None,
            )
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err("Release highlights aren’t available yet. Please try again.".into());
        }
        let mut bytes = Vec::new();
        response
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| "Could not read release highlights. Please try again.".to_owned())?;
        Snapshot::decode(&bytes, PLATFORM, REVISION)
    }

    pub fn me(&self, token: &str) -> Result<Account, ApiError> {
        self.request(Method::GET, "api/account/me", Some(token), None, None)
    }

    /// Fire-and-forget batch of loader caper squishes and dizzy flings.
    pub fn report_squishes(&self, token: Option<&str>, squishes: u32, flings: u32, client: &str) {
        let mut remaining_squishes = squishes;
        let mut remaining_flings = flings;
        while remaining_squishes > 0 || remaining_flings > 0 {
            let batch_squishes = remaining_squishes.min(200);
            let batch_flings = remaining_flings.min(200);
            remaining_squishes -= batch_squishes;
            remaining_flings -= batch_flings;
            let _ = self.raw(
                Method::POST,
                "api/squishes",
                token,
                None,
                Some(json!({
                    "squishes": batch_squishes,
                    "flings": batch_flings,
                    "client": client,
                })),
            );
        }
    }

    pub fn request_code(&self, email: &str) -> Result<crate::sign_in::CodeChallenge, ApiError> {
        let value: Value = self.request(
            Method::POST,
            "api/auth/email/request",
            None,
            None,
            Some(json!({"email":email})),
        )?;
        let challenge_id = value["challengeId"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| invalid("Couldn\u{2019}t send a sign-in code. Try again."))?;
        Ok(crate::sign_in::CodeChallenge {
            challenge_id,
            resend_after_seconds: value["resendAfterSeconds"].as_u64(),
            resends_remaining: value["resendsRemaining"]
                .as_u64()
                .map(|count| u8::try_from(count).unwrap_or(u8::MAX)),
            reused: value["reused"].as_bool().unwrap_or(false),
        })
    }

    pub fn verify_code(&self, challenge: &str, code: &str) -> Result<(Account, String), ApiError> {
        #[derive(serde::Deserialize)]
        struct Verified {
            account: Account,
            token: String,
        }
        let verified: Verified = self.request(
            Method::POST,
            "api/auth/email/verify",
            None,
            None,
            Some(json!({"challengeId":challenge,"code":code,"tokenTransport":"bearer"})),
        )?;
        if verified.token.is_empty() {
            return Err(invalid("Couldn\u{2019}t sign in. Try again."));
        }
        Ok((verified.account, verified.token))
    }

    pub fn update_profile(
        &self,
        token: &str,
        username: &str,
        display_name: &str,
        avatar: Option<Value>,
    ) -> Result<Account, ApiError> {
        let mut body = json!({"username":username,"displayName":display_name});
        if let Some(avatar) = avatar {
            body["avatar"] = avatar;
        }
        let account = self.request(
            Method::POST,
            "api/account/profile",
            Some(token),
            None,
            Some(body),
        )?;
        // The next conversation mints a session carrying the new author name.
        *self.chat_session.lock().unwrap() = None;
        Ok(account)
    }

    #[cfg(test)]
    pub fn regenerate_avatar(&self, token: &str) -> Result<Account, ApiError> {
        self.request(
            Method::POST,
            "api/account/avatar/regenerate",
            Some(token),
            None,
            None,
        )
    }

    pub fn avatar_history(
        &self,
        token: &str,
        cursor: Option<&str>,
    ) -> Result<crate::pictures::History, ApiError> {
        let path = cursor.map_or_else(
            || "api/account/avatar/history".to_owned(),
            |cursor| format!("api/account/avatar/history?cursor={cursor}"),
        );
        self.request(Method::GET, &path, Some(token), None, None)
    }

    pub fn select_avatar(
        &self,
        token: &str,
        asset: &str,
        expected: Option<&str>,
    ) -> Result<Account, ApiError> {
        self.request(
            Method::POST,
            "api/account/avatar/select",
            Some(token),
            None,
            Some(json!({"avatarAsset": asset, "expectedAvatarAsset": expected})),
        )
    }

    /// `DELETE /api/account/avatar`: back to the saved mascot.
    pub fn remove_avatar(&self, token: &str) -> Result<Account, ApiError> {
        self.request(
            Method::DELETE,
            "api/account/avatar",
            Some(token),
            None,
            None,
        )
    }

    /// `DELETE /api/spaces/{space}/icon` (owners): back to the initial.
    pub fn remove_space_icon(&self, token: &str, space: &str) -> Result<Space, ApiError> {
        self.request(
            Method::DELETE,
            &format!("api/spaces/{space}/icon"),
            Some(token),
            None,
            None,
        )
    }

    /// `GET /api/emojis`: your spaces' custom emoji, in rail order.
    pub fn emoji_spaces(
        &self,
        token: &str,
    ) -> Result<Vec<crate::custom_emoji::EmojiSpace>, ApiError> {
        let body: Value = self.request(Method::GET, "api/emojis", Some(token), None, None)?;
        crate::custom_emoji::parse_spaces(&body)
            .ok_or_else(|| invalid("Couldn\u{2019}t load emoji. Try again."))
    }

    /// `GET /api/spaces/{space}/emojis`: its emoji, who added each, and
    /// what you may do.
    pub fn space_emojis(
        &self,
        token: &str,
        space: &str,
    ) -> Result<crate::custom_emoji::SpaceEmojiList, ApiError> {
        self.request(
            Method::GET,
            &format!("api/spaces/{space}/emojis"),
            Some(token),
            None,
            None,
        )
    }

    /// `POST /api/spaces/{space}/emojis`: names an uploaded picture.
    pub fn create_emoji(
        &self,
        token: &str,
        space: &str,
        asset: &str,
        name: &str,
    ) -> Result<crate::custom_emoji::CustomEmoji, ApiError> {
        self.request(
            Method::POST,
            &format!("api/spaces/{space}/emojis"),
            Some(token),
            None,
            Some(json!({"asset": asset, "name": name})),
        )
    }

    pub fn rename_emoji(
        &self,
        token: &str,
        space: &str,
        id: &str,
        name: &str,
    ) -> Result<crate::custom_emoji::CustomEmoji, ApiError> {
        self.request(
            Method::PATCH,
            &format!("api/spaces/{space}/emojis/{id}"),
            Some(token),
            None,
            Some(json!({"name": name})),
        )
    }

    /// `DELETE`; one already gone counts as removed.
    pub fn remove_emoji(&self, token: &str, space: &str, id: &str) -> Result<(), ApiError> {
        match checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/emojis/{id}"),
            Some(token),
            None,
            None,
        )?) {
            Err(error) if error.status == Some(StatusCode::NOT_FOUND) => Ok(()),
            result => result.map(|_| ()),
        }
    }

    /// `PUT /api/spaces/{space}/emoji-sharing`: controls whether members can
    /// start reactions with this space's emoji in other spaces and DMs.
    pub fn set_emoji_sharing(
        &self,
        token: &str,
        space: &str,
        emoji_sharing: bool,
    ) -> Result<bool, ApiError> {
        let body: Value = self.request(
            Method::PUT,
            &format!("api/spaces/{space}/emoji-sharing"),
            Some(token),
            None,
            Some(json!({"emojiSharing": emoji_sharing})),
        )?;
        Ok(body["emojiSharing"].as_bool().unwrap_or(emoji_sharing))
    }

    /// The next conversation mints a session carrying the account's current
    /// name and picture.
    pub fn reset_chat_session(&self) {
        *self.chat_session.lock().unwrap() = None;
    }

    pub fn has_cached_chat_session(&self, token: Option<&str>) -> bool {
        token.is_some_and(|token| {
            self.chat_session
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|(owner, _)| owner == token)
        })
    }

    pub fn spaces(&self, token: &str) -> Result<Spaces, ApiError> {
        self.request(Method::GET, "api/spaces", Some(token), None, None)
    }

    /// Pair DMs and groups together (`groups=1`; without it the server
    /// leaves groups out for builds that require a peer on every row).
    pub fn direct_conversations(&self, token: &str) -> Result<DirectConversations, ApiError> {
        self.request(Method::GET, "api/dms?groups=1", Some(token), None, None)
    }

    /// The account's synced drafts, newest first (cleared ones too).
    pub fn drafts(&self, token: &str) -> Result<Vec<crate::saved_drafts::ServerDraft>, ApiError> {
        self.request::<crate::saved_drafts::DraftList>(
            Method::GET,
            "api/drafts",
            Some(token),
            None,
            None,
        )
        .map(|list| list.drafts)
    }

    /// Saves one draft's text (empty clears it); the answer is the saved draft.
    pub fn save_draft(
        &self,
        token: &str,
        save: &crate::saved_drafts::DraftSave,
    ) -> Result<crate::saved_drafts::ServerDraft, ApiError> {
        self.request(
            Method::PUT,
            "api/drafts",
            Some(token),
            None,
            Some(save.body()),
        )
    }

    /// Reports the device's IANA zone (`PUT /api/account/time-zone`).
    pub fn report_time_zone(&self, token: &str, zone: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::PUT,
            "api/account/time-zone",
            Some(token),
            None,
            Some(json!({"timeZone": zone})),
        )?)
        .map(|_| ())
    }

    /// The account's pending and failed scheduled messages, soonest first.
    pub fn scheduled_messages(
        &self,
        token: &str,
    ) -> Result<Vec<crate::scheduled::ScheduledMessage>, ApiError> {
        self.request::<crate::scheduled::ScheduledList>(
            Method::GET,
            "api/scheduled-messages",
            Some(token),
            None,
            None,
        )
        .map(|list| list.scheduled)
    }

    /// Who a message in `channel` reaches, by time zone.
    pub fn conversation_time_zones(
        &self,
        token: &str,
        channel: &str,
    ) -> Result<crate::scheduled::ConversationZones, ApiError> {
        self.request(
            Method::GET,
            &format!("api/conversations/{channel}/time-zones"),
            Some(token),
            None,
            None,
        )
    }

    /// Schedules a message with the conversation's chat token, like a send.
    pub fn schedule(
        &self,
        token: Option<&str>,
        chat_token: &str,
        channel: &str,
        request: &crate::scheduled::ScheduleRequest,
    ) -> Result<crate::scheduled::ScheduledMessage, ApiError> {
        self.request(
            Method::POST,
            &format!("api/chat/channels/{channel}/scheduled"),
            token,
            Some(chat_token),
            Some(request.body()),
        )
    }

    /// Moves (or sends now), edits the text of, or cancels one scheduled
    /// message.
    pub fn change_scheduled(
        &self,
        token: &str,
        id: &str,
        change: &crate::scheduled::Change,
    ) -> Result<crate::scheduled::ScheduledMessage, ApiError> {
        let path = format!("api/scheduled-messages/{id}");
        match change.body() {
            Some(body) => self.request(Method::PATCH, &path, Some(token), None, Some(body)),
            None => self.request(Method::DELETE, &path, Some(token), None, None),
        }
    }

    pub fn activity(
        &self,
        token: &str,
        filter: crate::activity::Filter,
        unread: bool,
        cursor: Option<&str>,
        through: Option<&crate::activity::Item>,
    ) -> Result<crate::activity::Page, ApiError> {
        let mut page: crate::activity::Page = self.request(
            Method::GET,
            &crate::activity::path(filter, unread, cursor),
            Some(token),
            None,
            None,
        )?;
        // Refresh the loaded window, including rows displaced into later pages.
        while let (Some(oldest), Some(next), Some(last)) =
            (through, page.next_cursor.as_deref(), page.items.last())
        {
            if page.items.iter().any(|item| item.id == oldest.id)
                || chrono::DateTime::parse_from_rfc3339(&last.created_at)
                    .ok()
                    .zip(chrono::DateTime::parse_from_rfc3339(&oldest.created_at).ok())
                    .is_none_or(|(last, oldest)| last < oldest)
            {
                break;
            }
            let next = self.activity(token, filter, unread, Some(next), None)?;
            page.items.extend(next.items);
            page.next_cursor = next.next_cursor;
            page.unread_count = next.unread_count;
        }
        Ok(page)
    }

    /// Marks notifications read in one request (a row's group: 1 to 100 IDs).
    pub fn read_activity(
        &self,
        token: &str,
        ids: &[&str],
    ) -> Result<crate::activity::Read, ApiError> {
        self.request(
            Method::POST,
            "api/notifications/inbox/read",
            Some(token),
            None,
            Some(json!({"ids": ids})),
        )
    }

    /// Mark as read from a system notification: the conversation (or the
    /// thread, for a thread reply) up to `message`.
    pub fn read_from_notification(
        &self,
        token: &str,
        message: &str,
    ) -> Result<crate::os_notifications::ActionResult, ApiError> {
        self.request(
            Method::POST,
            &format!("api/notifications/messages/{}/read", message_path(message)?),
            Some(token),
            None,
            None,
        )
    }

    /// Reply from a system notification, where the in-app inbox would: in
    /// the thread for a thread reply, otherwise as a reply to `message`.
    pub fn reply_from_notification(
        &self,
        token: &str,
        message: &str,
        client_message_id: uuid::Uuid,
        text: &str,
    ) -> Result<crate::os_notifications::ActionResult, ApiError> {
        self.request(
            Method::POST,
            &format!(
                "api/notifications/messages/{}/reply",
                message_path(message)?
            ),
            Some(token),
            None,
            // As text: uuid's serde feature is on only where another
            // dependency enables it (Linux), not on Windows.
            Some(json!({"clientMessageId": client_message_id.to_string(), "text": text})),
        )
    }

    /// `GET /api/feedback[?before=<cursor>]`: the Caper team's inbox, newest
    /// first. Everyone else gets 404.
    /// `archived` lists only archived threads' reports.
    pub fn search(
        &self,
        token: &str,
        query: &crate::search::SearchQuery,
    ) -> Result<crate::search::SearchPage, ApiError> {
        self.request(Method::GET, &query.path(), Some(token), None, None)
    }

    pub fn search_custom_emojis(
        &self,
        token: &str,
        query: &str,
        space_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::search::CustomEmojiSearchHit>, ApiError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.append_pair("q", trimmed);
        ser.append_pair("limit", &limit.clamp(1, 60).to_string());
        if let Some(sid) = space_id.filter(|s| !s.is_empty()) {
            ser.append_pair("spaceId", sid);
        }
        let path = format!("api/emojis/search?{}", ser.finish());
        let page: crate::search::CustomEmojiSearchPage =
            self.request(Method::GET, &path, Some(token), None, None)?;
        Ok(page.items)
    }

    pub fn search_history(
        &self,
        token: &str,
        scope: crate::search::SearchScope,
        space_id: Option<&str>,
    ) -> Result<crate::search::SearchHistoryPage, ApiError> {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.append_pair("scope", scope.as_str());
        if scope == crate::search::SearchScope::Space
            && let Some(sid) = space_id.filter(|s| !s.is_empty())
        {
            ser.append_pair("spaceId", sid);
        }
        let path = format!("api/search/history?{}", ser.finish());
        self.request(Method::GET, &path, Some(token), None, None)
    }

    pub fn record_search_history(
        &self,
        token: &str,
        scope: crate::search::SearchScope,
        space_id: Option<&str>,
        query: &str,
        filters: &crate::search::SearchFilters,
        sort: crate::search::SearchSort,
    ) -> Result<crate::search::SearchHistoryItem, ApiError> {
        let body = json!({
            "scope": scope.as_str(),
            "spaceId": if scope == crate::search::SearchScope::Space { space_id } else { None },
            "query": query.trim(),
            "filters": filters,
            "sort": sort.as_str(),
        });
        self.request(
            Method::POST,
            "api/search/history",
            Some(token),
            None,
            Some(body),
        )
    }

    pub fn delete_search_history_item(&self, token: &str, id: &str) -> Result<(), ApiError> {
        let encoded: String = url::form_urlencoded::byte_serialize(id.as_bytes()).collect();
        let path = format!("api/search/history/{encoded}");
        let _: Value = self.request(Method::DELETE, &path, Some(token), None, None)?;
        Ok(())
    }

    pub fn clear_search_history(
        &self,
        token: &str,
        space_id: Option<&str>,
    ) -> Result<(), ApiError> {
        let path = match space_id.filter(|s| !s.is_empty()) {
            Some(sid) => {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("spaceId", sid);
                format!("api/search/history?{}", ser.finish())
            }
            None => "api/search/history".to_owned(),
        };
        let _: Value = self.request(Method::DELETE, &path, Some(token), None, None)?;
        Ok(())
    }

    pub fn feedback(
        &self,
        token: &str,
        before: Option<&str>,
        archived: bool,
    ) -> Result<crate::feedback::Page, ApiError> {
        let query: Vec<String> = archived
            .then(|| "archived=true".to_owned())
            .into_iter()
            .chain(before.map(|cursor| format!("before={cursor}")))
            .collect();
        let path = if query.is_empty() {
            "api/feedback".to_owned()
        } else {
            format!("api/feedback?{}", query.join("&"))
        };
        self.request(Method::GET, &path, Some(token), None, None)
    }

    /// `PUT /api/feedback/archive`: archives or restores every report in a
    /// thread, for the whole team. 204 on success.
    pub fn archive_feedback(
        &self,
        token: &str,
        channel: &str,
        thread_root: &str,
        archived: bool,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::PUT,
            "api/feedback/archive",
            Some(token),
            None,
            Some(serde_json::json!({
                "channelId": channel,
                "threadRootId": thread_root,
                "archived": archived,
            })),
        )?)
        .map(|_| ())
    }

    pub fn people(&self, token: &str) -> Result<People, ApiError> {
        self.request(Method::GET, "api/people", Some(token), None, None)
    }

    pub fn lookup_direct(&self, token: &str, username: &str) -> Result<Person, ApiError> {
        self.request(
            Method::POST,
            "api/dms/lookup",
            Some(token),
            None,
            Some(json!({"username": username})),
        )
    }

    pub fn create_direct(
        &self,
        token: &str,
        username: &str,
    ) -> Result<DirectConversation, ApiError> {
        self.request(
            Method::POST,
            "api/dms",
            Some(token),
            None,
            Some(json!({"username": username})),
        )
    }

    /// Starts a group with two or more other people, or reopens the one with
    /// exactly them unless `separate`.
    pub fn create_group(
        &self,
        token: &str,
        usernames: &[String],
        separate: bool,
    ) -> Result<DirectConversation, ApiError> {
        self.request(
            Method::POST,
            "api/dms/groups",
            Some(token),
            None,
            Some(json!({"usernames": usernames, "new": separate})),
        )
    }

    /// An empty or `None` name shows the members' names again.
    pub fn rename_group(
        &self,
        token: &str,
        id: &str,
        name: Option<&str>,
    ) -> Result<DirectConversation, ApiError> {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        self.request(
            Method::PATCH,
            &format!("api/dms/{id}/group"),
            Some(token),
            None,
            Some(json!({"name": name})),
        )
    }

    /// Any member adds people; those already in it are ignored.
    pub fn add_group_members(
        &self,
        token: &str,
        id: &str,
        usernames: &[String],
    ) -> Result<DirectConversation, ApiError> {
        self.request(
            Method::POST,
            &format!("api/dms/{id}/members"),
            Some(token),
            None,
            Some(json!({"usernames": usernames})),
        )
    }

    /// Your own account ID leaves the group; the owner removes anyone else.
    pub fn remove_group_member(
        &self,
        token: &str,
        id: &str,
        account: &str,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/dms/{id}/members/{account}"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    /// Accepts an incoming message request; idempotent.
    pub fn accept_direct(&self, token: &str, id: &str) -> Result<DirectConversation, ApiError> {
        self.request(
            Method::POST,
            &format!("api/dms/{id}/accept"),
            Some(token),
            None,
            None,
        )
    }

    /// Hides an incoming request from you only; the sender is not told.
    pub fn decline_direct(&self, token: &str, id: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::POST,
            &format!("api/dms/{id}/decline"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn blocks(&self, token: &str) -> Result<Blocks, ApiError> {
        self.request(Method::GET, "api/blocks", Some(token), None, None)
    }

    /// `PUT` (block) or `DELETE` (unblock) `/api/blocks/{account}`; idempotent.
    pub fn set_block(&self, token: &str, account: &str, blocked: bool) -> Result<(), ApiError> {
        let method = if blocked { Method::PUT } else { Method::DELETE };
        checked(self.raw(
            method,
            &format!("api/blocks/{account}"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn privacy(&self, token: &str) -> Result<Privacy, ApiError> {
        self.request(Method::GET, "api/account/privacy", Some(token), None, None)
    }

    pub fn save_privacy(&self, token: &str, direct_messages: &str) -> Result<Privacy, ApiError> {
        self.request(
            Method::PUT,
            "api/account/privacy",
            Some(token),
            None,
            Some(json!({"directMessages": direct_messages})),
        )
    }

    pub fn typing_status(&self, token: &str) -> Result<TypingStatus, ApiError> {
        self.request(
            Method::GET,
            "api/account/typing-status",
            Some(token),
            None,
            None,
        )
    }

    /// Saves the typing status; the answer is the status as stored (the verb
    /// tidied, or `None` for the plain word).
    pub fn save_typing_status(
        &self,
        token: &str,
        status: &TypingStatus,
    ) -> Result<TypingStatus, ApiError> {
        self.request(
            Method::PUT,
            "api/account/typing-status",
            Some(token),
            None,
            Some(json!({"emojis": status.emojis, "verb": status.verb})),
        )
    }

    pub fn notification_settings(&self, token: &str) -> Result<NotificationSettings, ApiError> {
        self.request(
            Method::GET,
            "api/notifications/settings",
            Some(token),
            None,
            None,
        )
    }

    /// Sets the account level; the answer is the full settings.
    pub fn save_notification_level(
        &self,
        token: &str,
        level: NotificationLevel,
    ) -> Result<NotificationSettings, ApiError> {
        self.request(
            Method::PUT,
            "api/notifications/settings",
            Some(token),
            None,
            Some(json!({"level": level.as_str()})),
        )
    }

    /// Sets the account's voice-start notification choice.
    pub fn save_voice_started(
        &self,
        token: &str,
        enabled: bool,
    ) -> Result<NotificationSettings, ApiError> {
        self.request(
            Method::PUT,
            "api/notifications/settings",
            Some(token),
            None,
            Some(json!({"voiceStarted": enabled})),
        )
    }

    /// Starts (`forever` or an RFC 3339 time) or ends (`None`) Do Not Disturb.
    pub fn save_paused_until(
        &self,
        token: &str,
        until: Option<&str>,
    ) -> Result<NotificationSettings, ApiError> {
        self.request(
            Method::PUT,
            "api/notifications/settings",
            Some(token),
            None,
            Some(json!({"pausedUntil": until})),
        )
    }

    /// Sets the chosen status: presence and Do Not Disturb together.
    pub fn save_status(
        &self,
        token: &str,
        presence: PresenceChoice,
        paused_until: Option<&str>,
    ) -> Result<NotificationSettings, ApiError> {
        self.request(
            Method::PUT,
            "api/notifications/settings",
            Some(token),
            None,
            Some(json!({"presence": presence.as_str(), "pausedUntil": paused_until})),
        )
    }

    /// `PUT` one field of a space, channel or DM override; `None` resets it.
    pub fn save_notification_override(
        &self,
        token: &str,
        scope: &Scope,
        change: &Change,
    ) -> Result<NotificationOverride, ApiError> {
        let path = match scope {
            Scope::Account => return Err(invalid("Invalid Caper endpoint.")),
            Scope::Space(space) => format!("api/spaces/{space}/notifications"),
            Scope::Channel { space, channel } => {
                format!("api/spaces/{space}/channels/{channel}/notifications")
            }
            Scope::Direct(id) => format!("api/dms/{id}/notifications"),
        };
        let body = match change {
            Change::VoiceStarted(enabled) => json!({"voiceStarted": enabled}),
            Change::HideMutedChannels(hide) => json!({"hideMutedChannels": hide}),
            Change::Level(level) => json!({"level": level.map(NotificationLevel::as_str)}),
            Change::Mute(until) => json!({"mutedUntil": until}),
            Change::Pause(_) | Change::Status { .. } => {
                return Err(invalid("Invalid Caper endpoint."));
            }
        };
        self.request(Method::PUT, &path, Some(token), None, Some(body))
    }

    pub fn read_direct(&self, token: &str, id: &str, seq: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::POST,
            &format!("api/dms/{id}/read"),
            Some(token),
            None,
            Some(json!({"seq": seq})),
        )?)
        .map(|_| ())
    }

    pub fn unread_spaces(&self, token: &str) -> Result<crate::model::UnreadSpaces, ApiError> {
        self.request(Method::GET, "api/spaces/unread", Some(token), None, None)
    }

    pub fn voice_activity(&self, token: &str) -> Result<Vec<String>, ApiError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Activity {
            space_ids: Vec<String>,
        }
        let activity: Activity = self.request(
            Method::GET,
            "api/spaces/voice-activity",
            Some(token),
            None,
            None,
        )?;
        Ok(activity.space_ids)
    }

    pub fn unread_threads(
        &self,
        token: &str,
        channel: &str,
    ) -> Result<BTreeMap<String, String>, ApiError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Thread {
            root_id: String,
            seq: String,
        }
        #[derive(serde::Deserialize)]
        struct Threads {
            threads: Vec<Thread>,
        }
        let response: Threads = self.request(
            Method::GET,
            &format!("api/chat/channels/{channel}/threads/unread"),
            Some(token),
            None,
            None,
        )?;
        Ok(response
            .threads
            .into_iter()
            .map(|thread| (thread.root_id, thread.seq))
            .collect())
    }

    pub fn read_thread(
        &self,
        token: &str,
        channel: &str,
        root: &str,
        seq: &str,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::PUT,
            &format!("api/chat/channels/{channel}/messages/{root}/thread/read"),
            Some(token),
            None,
            Some(json!({"seq":seq})),
        )?)
        .map(|_| ())
    }

    pub fn read_channel(
        &self,
        token: &str,
        space: &str,
        channel: &str,
        seq: &str,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::POST,
            &format!("api/spaces/{space}/channels/{channel}/read"),
            Some(token),
            None,
            Some(json!({"seq":seq})),
        )?)
        .map(|_| ())
    }

    pub fn read_space(&self, token: &str, space: &str) -> Result<Vec<(String, String)>, ApiError> {
        #[derive(serde::Deserialize)]
        struct ChannelSeq {
            id: String,
            seq: String,
        }
        #[derive(serde::Deserialize)]
        struct Response {
            #[serde(default)]
            channels: Vec<ChannelSeq>,
        }
        let body = checked(self.raw(
            Method::POST,
            &format!("api/spaces/{space}/read"),
            Some(token),
            None,
            None,
        )?)?;
        let response: Response = body
            .json()
            .map_err(|_| invalid("Something went wrong. Try again."))?;
        Ok(response
            .channels
            .into_iter()
            .map(|ch| (ch.id, ch.seq))
            .collect())
    }

    pub fn thread_subscription(
        &self,
        token: &str,
        channel: &str,
        root: &str,
    ) -> Result<(String, bool), ApiError> {
        #[derive(serde::Deserialize)]
        struct Response {
            state: String,
            #[serde(default)]
            participating: bool,
        }
        let body = checked(self.raw(
            Method::GET,
            &format!("api/chat/channels/{channel}/messages/{root}/thread/subscription"),
            Some(token),
            None,
            None,
        )?)?;
        let response: Response = body
            .json()
            .map_err(|_| invalid("Something went wrong. Try again."))?;
        Ok((response.state, response.participating))
    }

    pub fn set_thread_subscription(
        &self,
        token: &str,
        channel: &str,
        root: &str,
        state: &str,
    ) -> Result<(String, bool), ApiError> {
        #[derive(serde::Deserialize)]
        struct Response {
            state: String,
            #[serde(default)]
            participating: bool,
        }
        let body = checked(self.raw(
            Method::PUT,
            &format!("api/chat/channels/{channel}/messages/{root}/thread/subscription"),
            Some(token),
            None,
            Some(json!({ "state": state })),
        )?)?;
        let response: Response = body
            .json()
            .map_err(|_| invalid("Something went wrong. Try again."))?;
        Ok((response.state, response.participating))
    }

    /// Mark unread: moves the read position back to `seq` (just before the
    /// message) in a channel, DM or thread, unlike the reads above, which only
    /// advance.
    pub fn mark_unread(
        &self,
        token: &str,
        target: &UnreadTarget,
        seq: &str,
    ) -> Result<(), ApiError> {
        let (method, path) = match target {
            UnreadTarget::Channel { space, channel } => (
                Method::POST,
                format!("api/spaces/{space}/channels/{channel}/read"),
            ),
            UnreadTarget::Direct { conversation } => {
                (Method::POST, format!("api/dms/{conversation}/read"))
            }
            UnreadTarget::Thread { channel, root } => (
                Method::PUT,
                format!("api/chat/channels/{channel}/messages/{root}/thread/read"),
            ),
        };
        checked(self.raw(
            method,
            &path,
            Some(token),
            None,
            Some(json!({"seq": seq, "markUnread": true})),
        )?)
        .map(|_| ())
    }

    /// A message link's original and its space (`None` for a DM), or
    /// `Ok(None)` when this account can't see it: the API answers no access
    /// and no message alike.
    pub fn resolve_message_link(
        &self,
        token: &str,
        channel: &str,
        message: &str,
    ) -> Result<Option<crate::model::ForwardSource>, ApiError> {
        let id = |value: &str, length: usize| {
            value.len() == length && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
        };
        if !id(channel, 12) || !id(message, 15) {
            return Err(invalid("Invalid message link."));
        }
        match self.request::<crate::model::ForwardSource>(
            Method::GET,
            &format!("api/chat/message-links/{channel}/{message}"),
            Some(token),
            None,
            None,
        ) {
            Ok(source) if source.message.id == message && source.message.channel_id == channel => {
                Ok(Some(source))
            }
            Ok(_) => Err(invalid("Message is unavailable.")),
            Err(error) if error.status == Some(StatusCode::NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn general_history(&self, token: Option<&str>) -> Result<History, ApiError> {
        self.request(Method::GET, "api/chat/general", token, None, None)
    }

    pub fn space(&self, token: &str, id: &str) -> Result<SpaceDetail, ApiError> {
        self.request(
            Method::GET,
            &format!("api/spaces/{id}"),
            Some(token),
            None,
            None,
        )
    }

    pub fn history(
        &self,
        token: Option<&str>,
        channel: &str,
        before: Option<&str>,
    ) -> Result<History, ApiError> {
        let path = before.map_or_else(
            || format!("api/chat/channels/{channel}/messages"),
            |cursor| format!("api/chat/channels/{channel}/messages?before={cursor}"),
        );
        self.request(Method::GET, &path, token, None, None)
    }

    pub fn message_context(
        &self,
        token: Option<&str>,
        channel: &str,
        root: Option<&str>,
        anchor: &str,
        newer: bool,
    ) -> Result<crate::model::MessageContext, ApiError> {
        let path = root.map_or_else(
            || format!("api/chat/channels/{channel}/messages"),
            |root| format!("api/chat/channels/{channel}/messages/{root}/thread"),
        );
        let mut url = self.base.join(&path).expect("valid API path");
        url.query_pairs_mut()
            .append_pair(if newer { "after" } else { "around" }, anchor);
        self.request(Method::GET, url.as_str(), token, None, None)
    }

    pub fn chat_session(&self, token: Option<&str>, name: &str) -> Result<ChatSession, ApiError> {
        if let Some(token) = token
            && let Some((owner, session)) = self.chat_session.lock().unwrap().as_ref()
            && owner == token
        {
            return Ok(session.clone());
        }
        let session: ChatSession = self.request(
            Method::POST,
            "api/chat/session",
            token,
            None,
            Some(json!({"name":name})),
        )?;
        if let Some(token) = token
            && !session.author.is_guest
        {
            *self.chat_session.lock().unwrap() = Some((token.to_owned(), session.clone()));
        }
        Ok(session)
    }

    pub fn forward_destinations(
        &self,
        token: &str,
    ) -> Result<crate::model::ForwardDestinations, ApiError> {
        self.request(
            Method::GET,
            "api/chat/forward-destinations",
            Some(token),
            None,
            None,
        )
    }

    pub fn forward(
        &self,
        token: &str,
        chat_token: &str,
        source: &Message,
        destination: &str,
        key: &str,
        text: &str,
    ) -> Result<Message, ApiError> {
        self.request(Method::POST, &format!("api/chat/channels/{destination}/forwards"), Some(token), Some(chat_token),
            Some(json!({"sourceChannelId":source.channel_id,"sourceMessageId":source.id,"clientMessageId":key,"text":text})))
    }

    pub fn forward_conversation(
        &self,
        token: &str,
        wrapper: &Message,
        before: Option<&str>,
    ) -> Result<crate::model::ForwardConversation, ApiError> {
        let path = format!(
            "api/chat/channels/{}/forwards/{}/thread{}",
            wrapper.channel_id,
            wrapper.id,
            before
                .map(|seq| format!("?before={seq}"))
                .unwrap_or_default()
        );
        self.request(Method::GET, &path, Some(token), None, None)
    }

    pub fn typing(
        &self,
        token: Option<&str>,
        chat_token: &str,
        channel: &str,
        typing: bool,
    ) -> Result<(), ApiError> {
        let response = self.raw(
            Method::POST,
            &format!("api/chat/channels/{channel}/typing"),
            token,
            Some(chat_token),
            Some(json!({"typing":typing})),
        )?;
        checked(response).map(|_| ())
    }

    pub fn create_space(&self, token: &str, name: &str) -> Result<Space, ApiError> {
        self.request(
            Method::POST,
            "api/spaces",
            Some(token),
            None,
            Some(json!({"name":crate::names::space_name(name)})),
        )
    }

    pub fn update_space(&self, token: &str, id: &str, name: &str) -> Result<Space, ApiError> {
        self.request(
            Method::PATCH,
            &format!("api/spaces/{id}"),
            Some(token),
            None,
            Some(json!({"name":crate::names::space_name(name)})),
        )
    }

    /// Saves this account's spaces rail order, shared by every client.
    pub fn order_spaces(&self, token: &str, ids: &[String]) -> Result<(), ApiError> {
        checked(self.raw(
            Method::PUT,
            "api/spaces/order",
            Some(token),
            None,
            Some(json!({"spaces":ids})),
        )?)
        .map(|_| ())
    }

    pub fn delete_space(&self, token: &str, id: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{id}"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn create_channel(
        &self,
        token: &str,
        space: &str,
        name: &str,
        private: bool,
        category: Option<&str>,
    ) -> Result<Channel, ApiError> {
        let mut body = json!({"name":name,"private":private});
        if let Some(category) = category {
            body["category"] = json!(category);
        }
        self.request(
            Method::POST,
            &format!("api/spaces/{space}/channels"),
            Some(token),
            None,
            Some(body),
        )
    }

    /// Creates a category, or renames it and sets its emoji with `category`.
    pub fn save_category(
        &self,
        token: &str,
        space: &str,
        category: Option<&str>,
        name: &str,
        emoji: Option<&str>,
    ) -> Result<(), ApiError> {
        let body = Some(json!({"name":name,"emoji":emoji}));
        checked(match category {
            Some(id) => self.raw(
                Method::PATCH,
                &format!("api/spaces/{space}/categories/{id}"),
                Some(token),
                None,
                body,
            )?,
            None => self.raw(
                Method::POST,
                &format!("api/spaces/{space}/categories"),
                Some(token),
                None,
                body,
            )?,
        })
        .map(|_| ())
    }

    /// Its channels stay, listed without a category.
    pub fn delete_category(
        &self,
        token: &str,
        space: &str,
        category: &str,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/categories/{category}"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    /// Lists a channel under a category, or under none.
    pub fn set_channel_category(
        &self,
        token: &str,
        space: &str,
        channel: &str,
        category: Option<&str>,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::PUT,
            &format!("api/spaces/{space}/channels/{channel}/category"),
            Some(token),
            None,
            Some(json!({"category":category})),
        )?)
        .map(|_| ())
    }

    pub fn update_channel(
        &self,
        token: &str,
        space: &str,
        channel: &str,
        name: &str,
        private: bool,
    ) -> Result<Channel, ApiError> {
        self.request(
            Method::PATCH,
            &format!("api/spaces/{space}/channels/{channel}"),
            Some(token),
            None,
            Some(json!({"name":name,"private":private})),
        )
    }

    pub fn delete_channel(&self, token: &str, space: &str, channel: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/channels/{channel}"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn join_channel(
        &self,
        token: &str,
        space: &str,
        channel: &str,
    ) -> Result<Channel, ApiError> {
        self.request(
            Method::POST,
            &format!("api/spaces/{space}/channels/{channel}/membership"),
            Some(token),
            None,
            None,
        )
    }

    pub fn leave_channel(&self, token: &str, space: &str, channel: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/channels/{channel}/membership"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn accept_channel_invitation(
        &self,
        token: &str,
        space: &str,
        channel: &str,
    ) -> Result<Channel, ApiError> {
        self.request(
            Method::POST,
            &format!("api/spaces/{space}/channels/{channel}/invitation"),
            Some(token),
            None,
            None,
        )
    }

    pub fn decline_channel_invitation(
        &self,
        token: &str,
        space: &str,
        channel: &str,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/channels/{channel}/invitation"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn members(
        &self,
        token: &str,
        space: &str,
        channel: Option<&str>,
    ) -> Result<Members, ApiError> {
        let path = channel.map_or_else(
            || format!("api/spaces/{space}/members"),
            |channel| format!("api/spaces/{space}/channels/{channel}/members"),
        );
        self.request(Method::GET, &path, Some(token), None, None)
    }

    /// A page of the space's members after `after` (the previous page's
    /// `next`), or the members matching `query` across the whole space.
    pub fn member_page(
        &self,
        token: &str,
        space: &str,
        after: Option<&str>,
        query: Option<&str>,
    ) -> Result<crate::model::MemberPage, ApiError> {
        let mut url = self
            .base
            .join(&format!("api/spaces/{space}/members"))
            .expect("valid API path");
        if let Some(after) = after {
            url.query_pairs_mut().append_pair("after", after);
        }
        if let Some(query) = query.filter(|query| !query.is_empty()) {
            url.query_pairs_mut().append_pair("q", query);
        }
        self.request(Method::GET, url.as_str(), Some(token), None, None)
    }

    /// Creates a role just above `@everyone`, from a template key or blank.
    pub fn create_role(
        &self,
        token: &str,
        space: &str,
        name: &str,
        color: Option<u32>,
        permissions: Option<u64>,
        template: Option<&str>,
    ) -> Result<crate::model::Role, ApiError> {
        let mut body = json!({"name":name});
        if let Some(color) = color {
            body["color"] = json!(color);
        }
        if let Some(permissions) = permissions {
            body["permissions"] = json!(crate::permissions::format(permissions));
        }
        if let Some(template) = template {
            body["template"] = json!(template);
        }
        self.request(
            Method::POST,
            &format!("api/spaces/{space}/roles"),
            Some(token),
            None,
            Some(body),
        )
    }

    /// Changes a role's name, color (`Some(None)` clears it) or bits.
    pub fn update_role(
        &self,
        token: &str,
        space: &str,
        role: &str,
        name: Option<&str>,
        color: Option<Option<u32>>,
        permissions: Option<u64>,
    ) -> Result<(), ApiError> {
        let mut body = json!({});
        if let Some(name) = name {
            body["name"] = json!(name);
        }
        if let Some(color) = color {
            body["color"] = json!(color);
        }
        if let Some(permissions) = permissions {
            body["permissions"] = json!(crate::permissions::format(permissions));
        }
        checked(self.raw(
            Method::PATCH,
            &format!("api/spaces/{space}/roles/{role}"),
            Some(token),
            None,
            Some(body),
        )?)
        .map(|_| ())
    }

    pub fn delete_role(&self, token: &str, space: &str, role: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/roles/{role}"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    /// Every role but `@everyone`, highest first.
    pub fn order_roles(&self, token: &str, space: &str, roles: &[String]) -> Result<(), ApiError> {
        checked(self.raw(
            Method::PUT,
            &format!("api/spaces/{space}/roles/order"),
            Some(token),
            None,
            Some(json!({"roles":roles})),
        )?)
        .map(|_| ())
    }

    /// Sets a member's roles; answers the roles they now hold (roles at or
    /// above your rank stay as they were).
    pub fn set_member_roles(
        &self,
        token: &str,
        space: &str,
        member: &str,
        roles: &[String],
    ) -> Result<Vec<String>, ApiError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Held {
            role_ids: Vec<String>,
        }
        self.request::<Held>(
            Method::PUT,
            &format!("api/spaces/{space}/members/{member}/roles"),
            Some(token),
            None,
            Some(json!({"roleIds":roles})),
        )
        .map(|held| held.role_ids)
    }

    /// A channel's overwrites, `@everyone` first.
    pub fn overwrites(
        &self,
        token: &str,
        space: &str,
        channel: &str,
    ) -> Result<Vec<crate::model::Overwrite>, ApiError> {
        self.request::<crate::model::Overwrites>(
            Method::GET,
            &format!("api/spaces/{space}/channels/{channel}/overwrites"),
            Some(token),
            None,
            None,
        )
        .map(|list| list.overwrites)
    }

    /// Saves one overwrite; both empty removes it.
    #[allow(clippy::too_many_arguments)]
    pub fn set_overwrite(
        &self,
        token: &str,
        space: &str,
        channel: &str,
        kind: crate::model::OverwriteKind,
        id: &str,
        allow: u64,
        deny: u64,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::PUT,
            &format!(
                "api/spaces/{space}/channels/{channel}/overwrites/{}/{id}",
                kind.as_str()
            ),
            Some(token),
            None,
            Some(json!({
                "allow": crate::permissions::format(allow),
                "deny": crate::permissions::format(deny),
            })),
        )?)
        .map(|_| ())
    }

    pub fn delete_overwrite(
        &self,
        token: &str,
        space: &str,
        channel: &str,
        kind: crate::model::OverwriteKind,
        id: &str,
    ) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!(
                "api/spaces/{space}/channels/{channel}/overwrites/{}/{id}",
                kind.as_str()
            ),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    /// A page of the audit log, newest first, older than `before`, optionally filtered.
    pub fn audit_log(
        &self,
        token: &str,
        space: &str,
        before: Option<&str>,
        action: Option<&str>,
        channel_id: Option<&str>,
    ) -> Result<crate::model::AuditPage, ApiError> {
        let mut url = self
            .base
            .join(&format!("api/spaces/{space}/audit-log"))
            .expect("valid API path");
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(before) = before {
                pairs.append_pair("before", before);
            }
            if let Some(action) = action.filter(|v| !v.is_empty()) {
                pairs.append_pair("action", action);
            }
            if let Some(channel_id) = channel_id.filter(|v| !v.is_empty()) {
                pairs.append_pair("channelId", channel_id);
            }
        }
        self.request(Method::GET, url.as_str(), Some(token), None, None)
    }

    pub fn add_member(
        &self,
        token: &str,
        space: &str,
        channel: Option<&str>,
        username: &str,
    ) -> Result<Member, ApiError> {
        let path = channel.map_or_else(
            || format!("api/spaces/{space}/members"),
            |channel| format!("api/spaces/{space}/channels/{channel}/members"),
        );
        self.request(
            Method::POST,
            &path,
            Some(token),
            None,
            Some(json!({"username":username})),
        )
    }

    pub fn invitations(&self, token: &str, space: &str) -> Result<Members, ApiError> {
        self.request(
            Method::GET,
            &format!("api/spaces/{space}/invitations"),
            Some(token),
            None,
            None,
        )
    }

    pub fn cancel_invitation(&self, token: &str, space: &str, user: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/invitations/{user}"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn accept_invitation(&self, token: &str, space: &str) -> Result<Space, ApiError> {
        self.request(
            Method::POST,
            &format!("api/spaces/{space}/invitation"),
            Some(token),
            None,
            None,
        )
    }

    pub fn decline_invitation(&self, token: &str, space: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/invitation"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    /// The public preview of a live invite link; works signed in or out.
    pub fn invite_preview(
        &self,
        token: Option<&str>,
        code: &str,
    ) -> Result<InvitePreview, ApiError> {
        self.request(
            Method::GET,
            &format!("api/invites/{}", invite_path(code)?),
            token,
            None,
            None,
        )
    }

    pub fn join_invite(&self, token: &str, code: &str) -> Result<JoinedInvite, ApiError> {
        self.request(
            Method::POST,
            &format!("api/invites/{}/join", invite_path(code)?),
            Some(token),
            None,
            None,
        )
    }

    /// The space's live invite links, newest first (owners only).
    pub fn invite_links(&self, token: &str, space: &str) -> Result<Vec<InviteLink>, ApiError> {
        self.request::<InviteLinks>(
            Method::GET,
            &format!("api/spaces/{space}/invite-links"),
            Some(token),
            None,
            None,
        )
        .map(|value| value.links)
    }

    pub fn default_invite_link(
        &self,
        token: &str,
        space: &str,
        channel: Option<&str>,
    ) -> Result<InviteLink, ApiError> {
        let mut path = format!("api/spaces/{space}/invite-links/default");
        if let Some(channel) = channel {
            path.push_str("?channelId=");
            path.extend(url::form_urlencoded::byte_serialize(channel.as_bytes()));
        }
        self.request(Method::POST, &path, Some(token), None, None)
    }

    pub fn regenerate_invite_link(
        &self,
        token: &str,
        space: &str,
        code: &str,
    ) -> Result<InviteLink, ApiError> {
        self.request(
            Method::POST,
            &format!(
                "api/spaces/{space}/invite-links/{}/regenerate",
                invite_path(code)?
            ),
            Some(token),
            None,
            None,
        )
    }

    /// `max_age` in seconds (1 minute to 365 days) and `max_uses` (1 to 10,000);
    /// `None` never expires or allows unlimited joins.
    pub fn create_invite_link(
        &self,
        token: &str,
        space: &str,
        channel: Option<&str>,
        max_age: Option<u32>,
        max_uses: Option<u32>,
    ) -> Result<InviteLink, ApiError> {
        self.request(
            Method::POST,
            &format!("api/spaces/{space}/invite-links"),
            Some(token),
            None,
            Some(json!({"channelId":channel,"maxAge":max_age,"maxUses":max_uses})),
        )
    }

    pub fn revoke_invite_link(&self, token: &str, space: &str, code: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/invite-links/{}", invite_path(code)?),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    /// The space's vanity link name, `None` without one (owners only).
    pub fn vanity_link(&self, token: &str, space: &str) -> Result<Option<String>, ApiError> {
        self.request::<VanityLink>(
            Method::GET,
            &format!("api/spaces/{space}/vanity-link"),
            Some(token),
            None,
            None,
        )
        .map(|value| value.code)
    }

    /// Claims `code` as the vanity link, replacing the current one.
    pub fn set_vanity_link(
        &self,
        token: &str,
        space: &str,
        code: &str,
    ) -> Result<String, ApiError> {
        self.request::<VanityLink>(
            Method::PUT,
            &format!("api/spaces/{space}/vanity-link"),
            Some(token),
            None,
            Some(json!({ "code": code })),
        )
        .map(|value| value.code.unwrap_or_default())
    }

    pub fn remove_vanity_link(&self, token: &str, space: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::DELETE,
            &format!("api/spaces/{space}/vanity-link"),
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    /// Where "joined the space" messages go (owner only); `None` turns them
    /// off. Answers with the channel saved.
    pub fn set_join_channel(
        &self,
        token: &str,
        space: &str,
        channel: Option<&str>,
    ) -> Result<Option<String>, ApiError> {
        self.request::<JoinChannel>(
            Method::PUT,
            &format!("api/spaces/{space}/join-channel"),
            Some(token),
            None,
            Some(json!({ "channelId": channel })),
        )
        .map(|value| value.channel_id)
    }

    /// The official Caper space and whether to offer it (`space` is `None`
    /// when there is none).
    pub fn official_space(&self, token: &str) -> Result<OfficialSpace, ApiError> {
        self.request(Method::GET, "api/official-space", Some(token), None, None)
    }

    /// Joins the official space, which also answers the offer: its `space`
    /// and the channel to open (`joined` is not needed).
    pub fn join_official_space(&self, token: &str) -> Result<JoinedInvite, ApiError> {
        self.request(
            Method::POST,
            "api/official-space/join",
            Some(token),
            None,
            None,
        )
    }

    /// "Not now": the offer doesn't come back on any device.
    pub fn dismiss_official_space(&self, token: &str) -> Result<(), ApiError> {
        checked(self.raw(
            Method::POST,
            "api/official-space/dismiss",
            Some(token),
            None,
            None,
        )?)
        .map(|_| ())
    }

    pub fn remove_member(
        &self,
        token: &str,
        space: &str,
        channel: Option<&str>,
        member: &str,
    ) -> Result<(), ApiError> {
        let path = channel.map_or_else(
            || format!("api/spaces/{space}/members/{member}"),
            |channel| format!("api/spaces/{space}/channels/{channel}/members/{member}"),
        );
        checked(self.raw(Method::DELETE, &path, Some(token), None, None)?).map(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send(
        &self,
        token: Option<&str>,
        chat_token: &str,
        channel: &str,
        client_id: &str,
        text: &str,
        attachment_ids: &[String],
        spoiler_attachment_ids: &[String],
        thread: (Option<&str>, bool),
        reply_to_id: Option<&str>,
        gif: Option<&crate::klipy::Gif>,
        suppress_embeds: bool,
    ) -> Result<Message, ApiError> {
        let mut body = json!({"clientMessageId":client_id,"text":text});
        // The author removed the composer's link preview.
        if suppress_embeds {
            body["suppressEmbeds"] = json!(true);
        }
        // Ids join the idempotency hash; the key is present only with files.
        if !attachment_ids.is_empty() {
            body["attachmentIds"] = json!(attachment_ids);
        }
        // A GIF travels alone (never with files) and joins the hash too.
        if let Some(gif) = gif {
            body["gif"] = gif.to_value();
        }
        if !spoiler_attachment_ids.is_empty() {
            body["spoilerAttachmentIds"] = json!(spoiler_attachment_ids);
        }
        if let Some(root) = thread.0 {
            body["threadRootId"] = json!(root);
            body["broadcast"] = json!(thread.1);
        }
        if let Some(id) = reply_to_id {
            body["replyToId"] = json!(id);
        }
        self.request(
            Method::POST,
            &format!("api/chat/channels/{channel}/messages"),
            token,
            Some(chat_token),
            Some(body),
        )
    }

    /// The card a link will get, for the composer (`POST /api/embeds/preview`,
    /// signed-in accounts). `None` when it has none or previews are
    /// unavailable (an unconfigured server answers 503, a busy one 429).
    pub fn embed_preview(&self, token: &str, url: &str) -> Option<crate::model::Embed> {
        let response = self
            .raw(
                Method::POST,
                "api/embeds/preview",
                Some(token),
                None,
                Some(json!({"url":url})),
            )
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let body: Value = response.json().ok()?;
        crate::model::Embed::parse(&body["embed"])
    }

    /// `GET /api/klipy`: `None` (404) while GIFs are off on this server.
    pub fn klipy(&self, token: &str) -> Result<Option<crate::klipy::Config>, ApiError> {
        match self.request(Method::GET, "api/klipy", Some(token), None, None) {
            Ok(config) => Ok(Some(config)),
            Err(error) if error.status == Some(StatusCode::NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Uploads are optional server configuration (503 without storage). Any
    /// failure hides the attach control; success carries compression settings.
    pub fn asset_usage(&self, token: &str) -> Result<Compression, ApiError> {
        let usage: Value =
            self.request(Method::GET, "api/assets/usage", Some(token), None, None)?;
        Ok(serde_json::from_value(usage["compression"].clone()).unwrap_or_default())
    }

    /// Speech to text for the draft (`POST /api/dictation`): the server keeps
    /// neither the audio nor the text.
    pub fn dictate(
        &self,
        token: &str,
        audio: Vec<u8>,
        content_type: &str,
    ) -> Result<String, ApiError> {
        let url = self
            .base
            .join("api/dictation")
            .map_err(|_| invalid("Invalid Caper endpoint."))?;
        let response = self
            .client
            .post(url)
            .bearer_auth(token)
            .header("content-type", content_type)
            // Transcribing a long recording can take a while.
            .timeout(Duration::from_secs(180))
            .body(audio)
            .send()
            .map_err(|_| ApiError {
                status: None,
                message: "Could not reach Caper. Check your connection and try again.".into(),
                attempts_remaining: None,
                retry_after_seconds: None,
                code: None,
            })?;
        let body: Value = checked(response)?
            .json()
            .map_err(|_| invalid("Couldn\u{2019}t transcribe your recording. Try again."))?;
        Ok(body["text"].as_str().unwrap_or_default().trim().to_owned())
    }

    /// Fresh signed URLs for visible attachments; ids the caller cannot see
    /// are omitted, and malformed entries are skipped.
    pub fn attachment_urls(
        &self,
        token: &str,
        ids: &[String],
    ) -> Result<BTreeMap<String, FreshUrl>, ApiError> {
        let body: Value = self.request(
            Method::POST,
            "api/assets/urls",
            Some(token),
            None,
            Some(json!({"ids": ids})),
        )?;
        Ok(body["urls"]
            .as_object()
            .map(|urls| {
                urls.iter()
                    .filter_map(|(id, value)| {
                        let fresh: FreshUrl = serde_json::from_value(value.clone()).ok()?;
                        let web =
                            |url: &str| url.starts_with("https://") || url.starts_with("http://");
                        // Processing files have only a preview so far.
                        ((fresh.url.is_some() || fresh.preview_url.is_some())
                            && fresh.url.as_deref().is_none_or(web)
                            && fresh.preview_url.as_deref().is_none_or(web))
                        .then(|| (id.clone(), fresh))
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// `POST /api/assets`: reserve quota and receive presigned uploads.
    pub fn create_asset(&self, token: &str, body: Value) -> Result<Value, UploadError> {
        let response = self
            .raw(Method::POST, "api/assets", Some(token), None, Some(body))
            .map_err(|error| UploadError::new(error.message))?;
        if !response.status().is_success() {
            return Err(upload_failure(response));
        }
        response
            .json()
            .map_err(|_| UploadError::new("Couldn\u{2019}t upload this file. Try again."))
    }

    /// `POST /api/assets/{id}/complete`: the API verifies the stored bytes
    /// (409: not arrived yet; 422: size or signature mismatch).
    pub fn complete_asset(&self, token: &str, id: &str) -> Result<Value, UploadError> {
        self.complete_asset_mode(token, id, false)
    }

    /// Draft avatar completion verifies storage without applying the picture.
    pub fn complete_asset_mode(
        &self,
        token: &str,
        id: &str,
        draft: bool,
    ) -> Result<Value, UploadError> {
        let response = self
            .raw(
                Method::POST,
                &format!(
                    "api/assets/{id}/complete{}",
                    if draft { "?draft=true" } else { "" }
                ),
                Some(token),
                None,
                None,
            )
            .map_err(|error| UploadError::new(error.message))?;
        if !response.status().is_success() {
            return Err(upload_failure(response));
        }
        response
            .json()
            .map_err(|_| UploadError::new("Couldn\u{2019}t upload this file. Try again."))
    }

    /// `POST /api/assets/{id}/parts`: presigned `PUT`s for some parts
    /// (numbered from 1) of a multipart upload, as `{"parts": [...]}`.
    pub fn asset_parts(&self, token: &str, id: &str, parts: &[u64]) -> Result<Value, UploadError> {
        let response = self
            .raw(
                Method::POST,
                &format!("api/assets/{id}/parts"),
                Some(token),
                None,
                Some(json!({ "parts": parts })),
            )
            .map_err(|error| UploadError::new(error.message))?;
        if !response.status().is_success() {
            return Err(upload_failure(response));
        }
        response
            .json()
            .map_err(|_| UploadError::new("Couldn\u{2019}t upload this file. Try again."))
    }

    /// Best-effort cancellation; server expiry remains the offline fallback.
    pub fn cancel_asset(&self, token: &str, id: &str) {
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return;
        }
        let _ = self.raw(
            Method::POST,
            &format!("api/assets/{id}/cancel"),
            Some(token),
            None,
            None,
        );
    }

    /// PUT exact bytes to a presigned storage URL with exactly the returned
    /// headers. The body sets Content-Length, which the URL signs. No account
    /// credentials are sent.
    pub fn put_presigned(
        &self,
        url: &str,
        headers: &BTreeMap<String, String>,
        body: reqwest::blocking::Body,
    ) -> Result<(), UploadError> {
        let url = media_url(url)
            .ok_or_else(|| UploadError::new("Couldn\u{2019}t upload this file. Try again."))?;
        let upload = self.upload_client()?;
        let mut request = upload.put(url);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request
            .body(body)
            .send()
            .map_err(|_| UploadError::new("The upload was interrupted."))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(UploadError::new("Storage refused the upload."))
        }
    }

    fn upload_client(&self) -> Result<&Client, UploadError> {
        if let Some(client) = self.upload.get() {
            return Ok(client);
        }
        // reqwest's blocking client cannot bound an upload's idle time without
        // also bounding its total time, so uploads keep no deadline; a stuck
        // one shows its progress and can be removed from the composer.
        let built = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(None)
            .pool_max_idle_per_host(2)
            .pool_idle_timeout(Duration::from_secs(30))
            .tcp_keepalive(Duration::from_secs(30))
            .redirect(Policy::none())
            .build()
            .map_err(|_| UploadError::new("Could not initialize secure networking."))?;
        Ok(self.upload.get_or_init(|| built))
    }

    /// Download attachment media from a signed CDN URL (no credentials).
    /// Errors carry the HTTP status, if any, for the expired-URL retry.
    /// Only images are fetched (previews and PNG/JPEG/GIF/WebP originals).
    /// `media_client` disables automatic decompression so it sends no
    /// `Accept-Encoding` and the CDN never answers with gzip; other
    /// files open in the system browser, which decodes gzip itself.
    /// Stream a media URL into `path` (the viewer’s Save; videos can be large,
    /// so there is no overall deadline, but a stalled response fails).
    fn media_http(&self) -> Option<&Client> {
        match &self.media {
            Some(client) => Some(client),
            None => shared_media_client(),
        }
    }

    pub fn download_media(&self, url: &str, path: &std::path::Path) -> Result<(), Option<u16>> {
        let url = media_url(url).ok_or(None)?;
        let mut response = self
            .media_http()
            .ok_or(None)?
            .get(url)
            .send()
            .map_err(|_| None)?;
        let status = response.status();
        if !status.is_success() {
            return Err(Some(status.as_u16()));
        }
        let mut file = std::fs::File::create(path).map_err(|_| None)?;
        if std::io::copy(&mut response, &mut file).is_err() {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(None);
        }
        Ok(())
    }

    pub fn fetch_media(&self, url: &str) -> Result<Vec<u8>, Option<u16>> {
        const MAX_MEDIA_BYTES: u64 = 40 * 1024 * 1024;
        let url = media_url(url).ok_or(None)?;
        let response = self
            .media_http()
            .ok_or(None)?
            .get(url)
            .timeout(Duration::from_secs(60))
            .send()
            .map_err(|_| None)?;
        let status = response.status();
        if !status.is_success() {
            return Err(Some(status.as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_MEDIA_BYTES)
        {
            return Err(None);
        }
        const MAX_PREALLOC: usize = 8 * 1024 * 1024;
        let capacity = response
            .content_length()
            .map_or(0, |length| (length as usize).min(MAX_PREALLOC));
        let mut bytes = Vec::with_capacity(capacity);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(response, MAX_MEDIA_BYTES + 1),
            &mut bytes,
        )
        .map_err(|_| None)?;
        if bytes.len() as u64 > MAX_MEDIA_BYTES {
            return Err(None);
        }
        Ok(bytes)
    }

    pub fn thread(
        &self,
        token: Option<&str>,
        channel: &str,
        root: &str,
        before: Option<&str>,
    ) -> Result<crate::model::ThreadHistory, ApiError> {
        let path = format!(
            "api/chat/channels/{channel}/messages/{root}/thread{}",
            before
                .map(|cursor| format!("?before={cursor}"))
                .unwrap_or_default()
        );
        self.request(Method::GET, &path, token, None, None)
    }

    pub fn react(
        &self,
        token: Option<&str>,
        chat_token: &str,
        channel: &str,
        message: &str,
        emoji: &str,
        active: bool,
    ) -> Result<ReactionUpdate, ApiError> {
        self.request(
            Method::PUT,
            &format!("api/chat/channels/{channel}/messages/{message}/reactions"),
            token,
            Some(chat_token),
            Some(json!({"emoji":emoji,"active":active})),
        )
    }

    pub fn edit_message(
        &self,
        token: Option<&str>,
        chat_token: &str,
        original: &Message,
        text: &str,
        attachments: Option<&[(String, bool)]>,
        gif: Option<Option<&crate::klipy::Gif>>,
    ) -> Result<Message, ApiError> {
        let mut body = json!({"text":text,"expectedRevision":original.revision});
        if let Some(items) = attachments {
            body["attachments"] = json!(
                items
                    .iter()
                    .map(|(id, spoiler)| json!({"id": id, "spoiler": spoiler}))
                    .collect::<Vec<_>>()
            );
        }
        if let Some(gif) = gif {
            body["gif"] = match gif {
                Some(gif) => gif.to_value(),
                None => serde_json::Value::Null,
            };
        }
        let message: Message = self.request(
            Method::PUT,
            &format!(
                "api/chat/channels/{}/messages/{}",
                original.channel_id, original.id
            ),
            token,
            Some(chat_token),
            Some(body),
        )?;
        Self::edit_snapshot(
            message,
            &original.channel_id,
            &original.id,
            "Couldn\u{2019}t save your edit. Try again.",
        )
    }

    /// Delete the author's own message, authorized like `edit_message`. The
    /// answer is the tombstone, which merges like an edit snapshot.
    pub fn delete_message(
        &self,
        token: Option<&str>,
        chat_token: &str,
        channel: &str,
        message: &str,
    ) -> Result<Message, ApiError> {
        let tombstone: Message = self.request(
            Method::DELETE,
            &format!("api/chat/channels/{channel}/messages/{message}"),
            token,
            Some(chat_token),
            None,
        )?;
        if tombstone.deleted_at.is_none() {
            return Err(invalid("Couldn\u{2019}t delete the message. Try again."));
        }
        Self::edit_snapshot(
            tombstone,
            channel,
            message,
            "Couldn\u{2019}t delete the message. Try again.",
        )
    }

    pub fn load_message(
        &self,
        token: Option<&str>,
        channel: &str,
        message: &str,
    ) -> Result<Message, ApiError> {
        let snapshot: Message = self.request(
            Method::GET,
            &format!("api/chat/channels/{channel}/messages/{message}"),
            token,
            None,
            None,
        )?;
        Self::edit_snapshot(
            snapshot,
            channel,
            message,
            "Couldn\u{2019}t load this message. Try again.",
        )
    }

    /// `message` itself, if it is the one asked for; else `failure`.
    fn edit_snapshot(
        message: Message,
        channel: &str,
        id: &str,
        failure: &str,
    ) -> Result<Message, ApiError> {
        if message.id != id || message.channel_id != channel || message.validate().is_err() {
            return Err(ApiError {
                status: None,
                message: failure.into(),
                attempts_remaining: None,
                retry_after_seconds: None,
                code: None,
            });
        }
        Ok(message)
    }

    pub fn message_versions(
        &self,
        token: Option<&str>,
        channel: &str,
        message: &str,
        before: Option<u32>,
    ) -> Result<crate::model::MessageVersions, ApiError> {
        let path = format!(
            "api/chat/channels/{channel}/messages/{message}/versions{}",
            before
                .map(|revision| format!("?before={revision}"))
                .unwrap_or_default()
        );
        let page: crate::model::MessageVersions =
            self.request(Method::GET, &path, token, None, None)?;
        if !page.valid(message, before) {
            return Err(ApiError {
                status: None,
                message: "Couldn\u{2019}t load the edit history. Try again.".into(),
                attempts_remaining: None,
                retry_after_seconds: None,
                code: None,
            });
        }
        Ok(page)
    }

    /// Who reacted to one message, with the same read access (and account
    /// token) as `history`.
    pub fn reactors(
        &self,
        token: Option<&str>,
        channel: &str,
        message: &str,
    ) -> Result<Reactors, ApiError> {
        self.request(
            Method::GET,
            &format!("api/chat/channels/{channel}/messages/{message}/reactions"),
            token,
            None,
            None,
        )
    }

    pub fn pin(
        &self,
        token: Option<&str>,
        chat_token: &str,
        channel: &str,
        message: &str,
        active: bool,
    ) -> Result<crate::model::PinUpdate, ApiError> {
        self.request(
            Method::PUT,
            &format!("api/chat/channels/{channel}/messages/{message}/pin"),
            token,
            Some(chat_token),
            Some(json!({"active":active})),
        )
    }

    /// Whether voice is enabled for the General demo (`channel` None, no
    /// credentials) or for one account channel, as web reads it.
    pub fn media_status(&self, token: Option<&str>, channel: Option<&str>) -> bool {
        let path = match channel {
            Some(channel) => format!("api/channels/{channel}/media/status"),
            None => "api/media/status".into(),
        };
        let token = channel.and(token);
        // Web treats any failure or non-success response as not enabled.
        self.request::<Value>(Method::GET, &path, token, None, None)
            .is_ok_and(|status| status["enabled"].as_bool() == Some(true))
    }

    /// Asks the API to create this member's provider session and TURN
    /// credentials before Join (web's `media.prepare`). Failures only mean an
    /// ordinary join.
    pub fn prepare_voice(&self, token: &str, channel: &str) {
        let path = format!("api/channels/{channel}/media/prepare");
        let _ = self.raw(Method::POST, &path, Some(token), None, Some(json!({})));
    }

    pub fn logout(&self, token: &str) -> Result<(), ApiError> {
        *self.chat_session.lock().unwrap() = None;
        let response = self.raw(Method::POST, "api/auth/logout", Some(token), None, None)?;
        checked(response).map(|_| ())
    }

    fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        chat_token: Option<&str>,
        body: Option<Value>,
    ) -> Result<T, ApiError> {
        checked(self.raw(method, path, token, chat_token, body)?)?
            .json()
            .map_err(|_| invalid("Something went wrong. Try again."))
    }

    fn raw(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        chat_token: Option<&str>,
        body: Option<Value>,
    ) -> Result<Response, ApiError> {
        let url = self
            .base
            .join(path)
            .map_err(|_| invalid("Invalid Caper endpoint."))?;
        let mut request = self.client.request(method, url);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(chat_token) = chat_token {
            request = request.header("x-caper-chat-token", chat_token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().map_err(|_| ApiError {
            status: None,
            message: "Could not reach Caper. Check your connection and try again.".into(),
            attempts_remaining: None,
            retry_after_seconds: None,
            code: None,
        })?;
        // Only 401 means the capability itself is invalid; a 403 is a refusal
        // (such as a block) that a new session would not change.
        if response.status() == StatusCode::UNAUTHORIZED
            && let Some(chat_token) = chat_token
        {
            let mut cached = self.chat_session.lock().unwrap();
            if cached
                .as_ref()
                .is_some_and(|(_, session)| session.token == chat_token)
            {
                *cached = None;
            }
        }
        Ok(response)
    }
}

/// Which app and release sends API requests, as `x-caper-client` for the
/// API's request logs: `windows/2026.11.19.3` (`CAPER_VERSION` from
/// release.yml), or the crate version in local builds.
fn client_label() -> reqwest::header::HeaderMap {
    let version = option_env!("CAPER_VERSION")
        .filter(|version| !version.is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    let label = format!("{}/{version}", std::env::consts::OS);
    let mut headers = reqwest::header::HeaderMap::new();
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&label) {
        headers.insert("x-caper-client", value);
    }
    headers
}

/// Storage and CDN addresses must be HTTPS, or plain HTTP on loopback for
/// local development servers.
/// How long a media download may go without receiving a byte.
pub(crate) const MEDIA_STALL: Duration = Duration::from_secs(30);

/// A client for signed CDN media with no overall deadline but a stall rule.
///
/// reqwest's *blocking* `timeout` is not a total deadline for the body: it
/// bounds sending the request until the response head arrives, and then each
/// `read` of the body separately. So a long download that keeps receiving
/// bytes runs to completion, while one where no bytes arrive for `stall`
/// fails. Per-request `.timeout(..)` would instead be a total deadline.
pub(crate) fn media_client(stall: Duration) -> reqwest::Result<Client> {
    crate::init_tls();
    Client::builder()
        .connect_timeout(Duration::from_secs(15).min(stall))
        .timeout(stall)
        .pool_max_idle_per_host(4)
        .pool_idle_timeout(Duration::from_secs(30))
        .redirect(Policy::none())
        .no_gzip()
        .no_brotli()
        .build()
}

/// Process-wide lazy client shared by CDN attachment fetches, the local media
/// proxy, and OS notification image downloads so they share one blocking
/// runtime thread, TLS root store, and connection pool.
pub(crate) fn shared_media_client() -> Option<&'static Client> {
    static SHARED: std::sync::OnceLock<Option<Client>> = std::sync::OnceLock::new();
    SHARED
        .get_or_init(|| media_client(MEDIA_STALL).ok())
        .as_ref()
}

pub fn media_url(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    (url.username().is_empty()
        && url.password().is_none()
        && (url.scheme() == "https" || (url.scheme() == "http" && local)))
        .then_some(url)
}

/// Web `failure`: storage-full and too-large are explicit; otherwise the
/// server's message.
fn upload_failure(response: Response) -> UploadError {
    let status = response.status();
    let body = response.json::<Value>().ok();
    let code = body
        .as_ref()
        .and_then(|body| body["code"].as_str())
        .map(str::to_owned);
    if code.as_deref() == Some("storage_full") {
        return UploadError {
            message: "You’ve used all of your file storage.".into(),
            storage_full: true,
            status: Some(status.as_u16()),
            code,
        };
    }
    let mut error = match code.as_deref() {
        Some("media_too_large") => UploadError::new("Photos, videos and audio can be up to 5 GB."),
        Some("upload_incomplete") => {
            UploadError::new("This file didn\u{2019}t upload completely. Try again.")
        }
        _ if status == StatusCode::PAYLOAD_TOO_LARGE => {
            UploadError::new("This file is too large to upload.")
        }
        _ => UploadError::new(
            body.as_ref()
                .and_then(|body| body["error"].as_str())
                .unwrap_or("This file could not be uploaded."),
        ),
    };
    error.status = Some(status.as_u16());
    error.code = code;
    error
}

fn checked(response: Response) -> Result<Response, ApiError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let retry_after_header = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let body = response.json::<Value>().ok();
    let code = body
        .as_ref()
        .and_then(|body| body["code"].as_str().map(str::to_owned));
    let message = match code.as_deref() {
        Some("dm_not_accepted") => "This person isn't accepting direct messages.".into(),
        Some("dm_blocked") => "You blocked this person. Unblock them to message them.".into(),
        Some("dm_review_account") => {
            "We got complaints from a few people, so this review account can only message the Caper team. Please message @grok.".into()
        }
        // Only for display: callers branch on `status` and `code`, never this text.
        _ => body
            .as_ref()
            .and_then(|body| body["error"].as_str().map(friendly_error))
            .unwrap_or_else(|| format!("Caper request failed ({status}).")),
    };
    Err(ApiError {
        status: Some(status),
        message,
        attempts_remaining: body
            .as_ref()
            .and_then(|body| body["attemptsRemaining"].as_u64()),
        retry_after_seconds: body
            .as_ref()
            .and_then(|body| body["retryAfterSeconds"].as_u64())
            .or(retry_after_header),
        code,
    })
}

/// Sentences for the API's lowercase error text, copied from web's
/// `friendlyError` (`apps/web/src/spaces/errors.ts`). Keys are the server's
/// exact strings.
const SERVER_ERRORS: &[(&str, &str)] = &[
    (
        "user not found",
        "User not found. Check the username and try again.",
    ),
    (
        "account not found",
        "User not found. Check the username and try again.",
    ),
    ("enter an exact username", "Enter an exact username."),
    (
        "invalid username",
        "Use 3–32 lowercase letters, numbers, or underscores.",
    ),
    (
        "user already in space",
        "This person is already in the space.",
    ),
    (
        "user already in channel",
        "This person already has access to this channel.",
    ),
    (
        "user already invited",
        "This person already has a pending invitation.",
    ),
    (
        "user must join the space first",
        "This person needs to join the space before you can add them to a channel.",
    ),
    (
        "invitation cooldown; try again after 24 hours",
        "This person recently responded to an invitation. You can invite them again after 24 hours.",
    ),
    (
        "too many invitation attempts; try again in 10 minutes",
        "Too many invitations. Try again in 10 minutes.",
    ),
    (
        "pending invitation limit reached",
        "Too many invitations are waiting for a response. Try again later.",
    ),
    (
        "membership limit reached",
        "You’ve reached the limit of spaces you can join. Leave one to join this space.",
    ),
    ("space limit reached", "You’ve reached your space limit."),
    (
        "invite link is invalid or has expired",
        "This invite link is invalid or has expired.",
    ),
    (
        "you can't join this space with a link; ask the owner to invite you",
        "You can’t join this space with a link. Ask the owner to invite you.",
    ),
    (
        "invite link limit reached",
        "This space has too many active invite links. Deactivate one to create another.",
    ),
    (
        "invite links cannot target private channels",
        "Invite links can only open public channels.",
    ),
    ("invalid vanity link", crate::invites::VANITY_NAME_ERROR),
    (
        "vanity link is taken",
        "That link is taken. Try another name.",
    ),
    (
        "vanity link limit reached",
        "This space has used 5 vanity links. Switch back to one of them.",
    ),
    (
        "channel limit reached",
        "This space has reached its channel limit.",
    ),
    (
        "channel name already exists",
        "A channel with that name already exists.",
    ),
    (
        "invalid channel name",
        "Use lowercase letters separated by single dashes.",
    ),
    (
        "invalid space name",
        "Enter a space name up to 80 characters.",
    ),
    (
        "owner cannot be removed",
        "The space owner can’t be removed.",
    ),
    (
        "missing permission",
        "You don’t have permission to do that.",
    ),
    (
        "role hierarchy",
        "You can only change roles and people below your highest role.",
    ),
    (
        "role limit reached",
        "This space has reached its limit of 100 roles.",
    ),
    (
        "public channels are self-joined",
        "Anyone in the space can join a public channel without an invitation.",
    ),
    ("resource not found", "That’s no longer available."),
    ("channel not found", "This channel is no longer available."),
    (
        "conversation not found",
        "This conversation is no longer available.",
    ),
    (
        "request not found",
        "This message request is no longer available.",
    ),
    ("you can't block yourself", "You can’t block yourself."),
    (
        "too many blocked accounts",
        "You’ve blocked the maximum number of accounts.",
    ),
    ("complete profile required", "Finish your profile first."),
    (
        "unauthorized",
        "You’re signed out. Sign in again to continue.",
    ),
    (
        "spaces unavailable",
        "Caper is having trouble right now. Try again in a moment.",
    ),
    (
        "messages unavailable",
        "Messages are unavailable right now. Try again in a moment.",
    ),
];

/// Readable text for a server `error`, as web's `friendlyError`: a known
/// sentence, or the text capitalized and punctuated ("a; b" reads "A. B.").
fn friendly_error(message: &str) -> String {
    if message.trim().is_empty() {
        return "That didn’t work. Try again.".into();
    }
    if let Some((_, sentence)) = SERVER_ERRORS.iter().find(|(key, _)| *key == message) {
        return (*sentence).into();
    }
    let text = message
        .trim()
        .split(';')
        .map(str::trim_start)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut characters = part.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(characters).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(". ");
    if text.ends_with(['.', '!', '?', '…']) {
        text
    } else {
        format!("{text}.")
    }
}

#[derive(serde::Deserialize)]
struct VanityLink {
    code: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct JoinChannel {
    channel_id: Option<String>,
}

/// Invite codes go into a path only after the shared format check.
fn invite_path(code: &str) -> Result<&str, ApiError> {
    if crate::invites::valid_code(code) {
        Ok(code)
    } else {
        Err(ApiError {
            status: Some(StatusCode::NOT_FOUND),
            message: crate::invites::INVALID_LINK.into(),
            attempts_remaining: None,
            retry_after_seconds: None,
            code: None,
        })
    }
}

/// A message ID as a URL path segment: never a path or query of its own.
fn message_path(message: &str) -> Result<&str, ApiError> {
    if (1..=64).contains(&message.len()) && message.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Ok(message)
    } else {
        Err(invalid("Invalid message ID."))
    }
}

fn invalid(message: &str) -> ApiError {
    ApiError {
        status: None,
        message: message.into(),
        attempts_remaining: None,
        retry_after_seconds: None,
        code: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Api, friendly_error};
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn avatar_regeneration_posts_no_body_and_preserves_conflicts() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for (status, body) in [
                ("200 OK", r#"{"id":"self","avatarId":412}"#),
                ("409 Conflict", r#"{"error":"custom avatar present"}"#),
            ] {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line, "POST /api/account/avatar/regenerate HTTP/1.1\r\n");
                let mut authorized = false;
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    let header = line.to_ascii_lowercase();
                    authorized |= header == "authorization: bearer test-token\r\n";
                    if let Some(length) = header.strip_prefix("content-length:") {
                        assert_eq!(length.trim(), "0");
                    }
                    assert!(!header.starts_with("transfer-encoding:"));
                }
                assert!(authorized);
                write!(reader.get_mut(), "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let account = api.regenerate_avatar("test-token").unwrap();
        assert_eq!(account.avatar_id, Some(412));
        assert!(account.avatar_asset.is_none());
        assert_eq!(
            api.regenerate_avatar("test-token")
                .unwrap_err()
                .status
                .unwrap()
                .as_u16(),
            409,
        );
        worker.join().unwrap();
    }

    #[test]
    fn code_request_limits_report_how_long_to_wait() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for (head, body) in [
                (
                    "429 Too Many Requests\r\nRetry-After: 900",
                    r#"{"error":"too many codes requested","retryAfterSeconds":15120}"#,
                ),
                ("429 Too Many Requests\r\nRetry-After: 754", "{}"),
                (
                    "202 Accepted",
                    r#"{"challengeId":"c","resendAfterSeconds":15120,"resendsRemaining":0,"reused":false}"#,
                ),
            ] {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line, "POST /api/auth/email/request HTTP/1.1\r\n");
                let mut length = 0;
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut request = vec![0; length];
                std::io::Read::read_exact(&mut reader, &mut request).unwrap();
                write!(reader.get_mut(), "HTTP/1.1 {head}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let limited = api.request_code("me@example.com").unwrap_err();
        assert_eq!(limited.status.unwrap().as_u16(), 429);
        assert_eq!(limited.retry_after_seconds, Some(15120));
        let header_only = api.request_code("me@example.com").unwrap_err();
        assert_eq!(header_only.retry_after_seconds, Some(754));
        let challenge = api.request_code("me@example.com").unwrap();
        assert_eq!(challenge.resends_remaining, Some(0));
        assert_eq!(
            challenge.resend_cooldown(),
            std::time::Duration::from_secs(15120)
        );
        worker.join().unwrap();
    }

    /// Serves one GET: the head, then each chunk after its delay, then holds
    /// the connection open until the returned sender is dropped.
    fn trickle(
        length: usize,
        chunks: Vec<(std::time::Duration, &'static [u8])>,
    ) -> (String, std::sync::mpsc::Sender<()>) {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/media.mp4", server.local_addr().unwrap());
        let (hold, held) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                line.clear();
            }
            let stream = reader.get_mut();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {length}\r\n\r\n"
            )
            .unwrap();
            stream.flush().unwrap();
            for (delay, chunk) in chunks {
                std::thread::sleep(delay);
                if stream
                    .write_all(chunk)
                    .and_then(|()| stream.flush())
                    .is_err()
                {
                    return;
                }
            }
            let _ = held.recv();
        });
        (url, hold)
    }

    #[test]
    fn media_downloads_fail_on_a_stall_but_not_on_a_long_steady_transfer() {
        use std::time::{Duration, Instant};
        let directory = std::env::temp_dir().join(format!("caper-save-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut api = Api::new("http://127.0.0.1:9").unwrap();
        api.media = Some(super::media_client(Duration::from_millis(300)).unwrap());

        // Headers and a first chunk, then nothing: Save fails instead of
        // hanging, and leaves no partial file behind.
        let (url, _hold) = trickle(1000, vec![(Duration::ZERO, b"0123456789")]);
        let path = directory.join("stalled.mp4");
        let started = Instant::now();
        assert_eq!(api.download_media(&url, &path), Err(None));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!path.exists());

        // A server that accepts but never answers fails the same way.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/media.mp4", silent.local_addr().unwrap());
        let started = Instant::now();
        assert_eq!(
            api.download_media(&url, &directory.join("silent.mp4")),
            Err(None)
        );
        assert!(started.elapsed() < Duration::from_secs(5));

        // Bytes keep arriving for well over the stall window in total, so
        // this is an idle rule, not an overall deadline.
        let chunks = (0..8)
            .map(|_| (Duration::from_millis(100), b"abcd".as_slice()))
            .collect();
        let (url, _hold) = trickle(32, chunks);
        let path = directory.join("steady.mp4");
        let started = Instant::now();
        assert_eq!(api.download_media(&url, &path), Ok(()));
        assert!(started.elapsed() > Duration::from_millis(600));
        assert_eq!(std::fs::read(&path).unwrap(), b"abcd".repeat(8));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn attachment_spoiler_send_contract_omits_empty_selection() {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for spoiler in [false, true] {
                let (stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["attachmentIds"], serde_json::json!(["a", "b"]));
                if spoiler {
                    assert_eq!(body["spoilerAttachmentIds"], serde_json::json!(["b"]));
                } else {
                    assert!(body.get("spoilerAttachmentIds").is_none());
                }
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 400 Fixture\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        for spoilers in [vec![], vec!["b".into()]] {
            assert!(
                api.send(
                    None,
                    "chat",
                    "channel",
                    "client",
                    "",
                    &["a".into(), "b".into()],
                    &spoilers,
                    (None, false),
                    None,
                    None,
                    false
                )
                .is_err()
            );
        }
        worker.join().unwrap();
    }

    #[test]
    fn whats_new_requests_exact_public_snapshot_and_rejects_mismatch_and_oversize() {
        use crate::whats_new::{MAX_BYTES, PLATFORM, REVISION};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let valid = serde_json::json!({
            "schema": 1, "platform": PLATFORM, "revision": REVISION, "sequence": 3,
            "releases": [{"sequence": 3, "revision": REVISION, "publishedAt": "2026-10-11T19:00:00Z", "highlights": []}]
        });
        let mut mismatch = valid.clone();
        mismatch["revision"] = serde_json::json!("0".repeat(40));
        let worker = std::thread::spawn(move || {
            for (status, body) in [
                (200, valid.to_string()),
                (200, mismatch.to_string()),
                (200, " ".repeat(MAX_BYTES + 1)),
                (404, String::new()),
            ] {
                let (stream, _) = server.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(
                    line,
                    format!(
                        "GET /api/whats-new?platform={PLATFORM}&revision={REVISION} HTTP/1.1\r\n"
                    )
                );
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    assert!(!line.to_ascii_lowercase().starts_with("authorization:"));
                    assert!(!line.to_ascii_lowercase().starts_with("x-caper-chat-token:"));
                }
                write!(reader.get_mut(), "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        assert!(api.whats_new().is_ok());
        for _ in 0..3 {
            assert!(api.whats_new().is_err());
        }
        worker.join().unwrap();
    }

    #[test]
    fn plain_http_is_allowed_only_on_loopback_including_ipv6() {
        for local in [
            "http://localhost:3000",
            "http://127.0.0.1:9",
            "http://[::1]:3000",
        ] {
            assert!(Api::new(local).is_ok(), "{local}");
        }
        for remote in ["http://caper.chat", "http://[::2]:3000", "ftp://127.0.0.1"] {
            assert!(Api::new(remote).is_err(), "{remote}");
        }
        assert!(Api::new("https://user:secret@caper.chat").is_err());
    }

    #[test]
    fn server_errors_read_as_web_sentences() {
        assert_eq!(
            friendly_error("channel name already exists"),
            "A channel with that name already exists."
        );
        assert_eq!(
            friendly_error("user must join the space first"),
            "This person needs to join the space before you can add them to a channel."
        );
        assert_eq!(
            friendly_error("user already in space"),
            "This person is already in the space."
        );
        assert_eq!(
            friendly_error("resource not found"),
            "That’s no longer available."
        );
        assert_eq!(
            friendly_error("invitation cooldown; try again after 24 hours"),
            "This person recently responded to an invitation. You can invite them again after 24 hours."
        );
        // Unknown text is capitalized and punctuated; readable text is kept.
        assert_eq!(
            friendly_error("too many things; try again later"),
            "Too many things. Try again later."
        );
        assert_eq!(friendly_error("message not found"), "Message not found.");
        assert_eq!(
            friendly_error("This channel is no longer accessible."),
            "This channel is no longer accessible."
        );
        assert_eq!(friendly_error("  "), "That didn’t work. Try again.");
    }

    #[test]
    fn invite_link_endpoints_send_choices_and_decode_responses() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let link = r#"{"code":"AbC123xYz9","channel":{"id":"chan00000002","name":"feedback"},"createdBy":{"username":"owner","displayName":"Owner","avatarId":3},"uses":0,"maxUses":10,"expiresAt":"2026-10-18T12:00:00Z","createdAt":"2026-10-11T12:00:00Z"}"#;
        let exchanges = [
            (
                "POST /api/spaces/space0000001/invite-links/AbC123xYz9/regenerate",
                None,
                true,
                "201 Created",
                link.to_owned(),
            ),
            (
                "POST /api/spaces/space0000001/invite-links/default",
                None,
                true,
                "200 OK",
                link.to_owned(),
            ),
            (
                "POST /api/spaces/space0000001/invite-links/default?channelId=chan00000002",
                None,
                true,
                "200 OK",
                link.to_owned(),
            ),
            (
                "POST /api/spaces/space0000001/invite-links",
                Some(r#"{"channelId":"chan00000002","maxAge":604800,"maxUses":10}"#),
                true,
                "201 Created",
                link.to_owned(),
            ),
            (
                "POST /api/spaces/space0000001/invite-links",
                Some(r#"{"channelId":null,"maxAge":null,"maxUses":null}"#),
                true,
                "409 Conflict",
                r#"{"error":"invite link limit reached"}"#.into(),
            ),
            (
                "GET /api/spaces/space0000001/invite-links",
                None,
                true,
                "200 OK",
                format!(r#"{{"links":[{link}]}}"#),
            ),
            (
                "DELETE /api/spaces/space0000001/invite-links/AbC123xYz9",
                None,
                true,
                "204 No Content",
                String::new(),
            ),
            (
                "GET /api/invites/AbC123xYz9",
                None,
                false,
                "200 OK",
                r#"{"code":"AbC123xYz9","space":{"name":"Studio"},"channel":null,"inviter":{"username":"owner","displayName":"Owner","avatarId":3},"memberCount":1,"expiresAt":null}"#.into(),
            ),
            (
                "GET /api/invites/Zz9Yy8Xx7W",
                None,
                false,
                "404 Not Found",
                r#"{"error":"invite link is invalid or has expired"}"#.into(),
            ),
            (
                "POST /api/invites/AbC123xYz9/join",
                None,
                true,
                "403 Forbidden",
                r#"{"error":"you can't join this space with a link; ask the owner to invite you"}"#.into(),
            ),
            (
                "POST /api/invites/AbC123xYz9/join",
                None,
                true,
                "200 OK",
                r#"{"space":{"id":"space0000001","name":"Studio","ownerId":"owner01"},"channelId":"chan00000002","joined":true}"#.into(),
            ),
        ];
        let worker = std::thread::spawn(move || {
            for (path, expected, authorized, status, body) in exchanges {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(request, format!("{path} HTTP/1.1\r\n"));
                let (mut length, mut bearer) = (0, false);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    bearer |= lower == "authorization: bearer account\r\n";
                    if let Some(value) = lower.strip_prefix("content-length: ") {
                        length = value.trim().parse().unwrap();
                    }
                }
                assert_eq!(bearer, authorized, "{path}");
                let mut sent = vec![0; length];
                std::io::Read::read_exact(&mut reader, &mut sent).unwrap();
                if let Some(expected) = expected {
                    assert_eq!(
                        serde_json::from_slice::<serde_json::Value>(&sent).unwrap(),
                        serde_json::from_str::<serde_json::Value>(expected).unwrap()
                    );
                } else {
                    assert!(sent.is_empty(), "{path} must be bodyless");
                }
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        assert_eq!(
            api.regenerate_invite_link("account", "space0000001", "AbC123xYz9")
                .unwrap()
                .code,
            "AbC123xYz9"
        );
        assert_eq!(
            api.default_invite_link("account", "space0000001", None)
                .unwrap()
                .code,
            "AbC123xYz9"
        );
        assert_eq!(
            api.default_invite_link("account", "space0000001", Some("chan00000002"))
                .unwrap()
                .channel
                .unwrap()
                .id,
            "chan00000002"
        );
        let created = api
            .create_invite_link(
                "account",
                "space0000001",
                Some("chan00000002"),
                Some(604_800),
                Some(10),
            )
            .unwrap();
        assert_eq!(created.code, "AbC123xYz9");
        assert_eq!(created.channel.unwrap().name, "feedback");
        assert_eq!(created.max_uses, Some(10));
        let limit = api
            .create_invite_link("account", "space0000001", None, None, None)
            .unwrap_err();
        assert_eq!(limit.status.map(|status| status.as_u16()), Some(409));
        assert_eq!(
            limit.message,
            "This space has too many active invite links. Deactivate one to create another."
        );
        let links = api.invite_links("account", "space0000001").unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].created_by.username, "owner");
        api.revoke_invite_link("account", "space0000001", "AbC123xYz9")
            .unwrap();
        let preview = api.invite_preview(None, "AbC123xYz9").unwrap();
        assert_eq!(preview.space.name, "Studio");
        assert_eq!(preview.member_count, 1);
        assert!(preview.channel.is_none());
        let expired = api.invite_preview(None, "Zz9Yy8Xx7W").unwrap_err();
        assert_eq!(
            expired.message,
            "This invite link is invalid or has expired."
        );
        let refused = api.join_invite("account", "AbC123xYz9").unwrap_err();
        assert_eq!(refused.status.map(|status| status.as_u16()), Some(403));
        assert_eq!(
            refused.message,
            "You can’t join this space with a link. Ask the owner to invite you."
        );
        let joined = api.join_invite("account", "AbC123xYz9").unwrap();
        assert_eq!(joined.space.name, "Studio");
        assert_eq!(joined.channel_id.as_deref(), Some("chan00000002"));
        // A malformed code never reaches the network.
        let malformed = api.invite_preview(None, "../../x").unwrap_err();
        assert_eq!(
            malformed.message,
            "This invite link is invalid or has expired."
        );
        worker.join().unwrap();
    }

    #[test]
    fn reactor_list_uses_history_auth_and_decodes_people() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for (status, body) in [
                (
                    "200 OK",
                    r#"{"messageId":"m1","reactionSeq":"12","reactions":[{"emoji":"👍","authors":[{"id":"bob","username":"bob","displayName":"Bob B","avatarId":101},{"id":"alice","username":"alice","displayName":null,"avatarId":100}]}]}"#,
                ),
                ("404 Not Found", r#"{"error":"message not found"}"#),
            ] {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(
                    request,
                    "GET /api/chat/channels/c1/messages/m1/reactions HTTP/1.1\r\n"
                );
                let mut authorized = false;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    authorized |= lower == "authorization: bearer account\r\n";
                    assert!(
                        !lower.starts_with("x-caper-chat-token"),
                        "reading needs no chat session"
                    );
                }
                assert!(authorized, "the account token authorizes the read");
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let list = api.reactors(Some("account"), "c1", "m1").unwrap();
        assert_eq!(list.message_id, "m1");
        assert_eq!(list.reaction_seq, "12");
        let names: Vec<_> = list.reactions[0]
            .authors
            .iter()
            .map(|author| (author.id.as_str(), author.display_name.as_deref()))
            .collect();
        assert_eq!(names, [("bob", Some("Bob B")), ("alice", None)]);
        assert_eq!(list.reactions[0].authors[1].avatar_id, Some(100));
        let missing = api.reactors(Some("account"), "c1", "m1").unwrap_err();
        assert_eq!(missing.status.map(|status| status.as_u16()), Some(404));
        assert_eq!(missing.message, "Message not found.");
        worker.join().unwrap();
    }

    #[test]
    fn chat_session_is_minted_once_per_sign_in_and_replaced_only_after_401() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            let session = |token: &str| {
                format!(
                    r#"{{"token":"{token}","author":{{"id":"u","name":"User","isGuest":false}}}}"#
                )
            };
            let refused = r#"{"error":"this person isn't accepting direct messages","code":"dm_not_accepted"}"#;
            for (path, status, body) in [
                ("POST /api/chat/session", "200 OK", session("first")),
                (
                    "PUT /api/chat/channels/c/messages/m/reactions",
                    "403 Forbidden",
                    refused.into(),
                ),
                (
                    "PUT /api/chat/channels/c/messages/m/reactions",
                    "401 Unauthorized",
                    r#"{"error":"guest session expired"}"#.into(),
                ),
                ("POST /api/chat/session", "200 OK", session("second")),
                ("POST /api/chat/session", "200 OK", session("other-account")),
            ] {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(request, format!("{path} HTTP/1.1\r\n"));
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length: ")
                    {
                        length = value.trim().parse().unwrap();
                    }
                }
                std::io::Read::read_exact(&mut reader, &mut vec![0; length]).unwrap();
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let first = api.chat_session(Some("account"), "User").unwrap();
        assert_eq!(first.token, "first");
        assert_eq!(
            api.chat_session(Some("account"), "User").unwrap().token,
            "first",
            "navigation reuses the account's session"
        );
        let refused = api
            .react(Some("account"), "first", "c", "m", "👍", true)
            .unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("dm_not_accepted"));
        assert_eq!(
            api.chat_session(Some("account"), "User").unwrap().token,
            "first"
        );
        api.react(Some("account"), "first", "c", "m", "👍", true)
            .unwrap_err();
        assert_eq!(
            api.chat_session(Some("account"), "User").unwrap().token,
            "second"
        );
        assert_eq!(
            api.chat_session(Some("new-sign-in"), "User").unwrap().token,
            "other-account",
            "another sign-in never inherits the capability"
        );
        worker.join().unwrap();
    }

    #[test]
    fn request_block_and_privacy_endpoints_and_dm_error_codes() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let exchanges = [
            (
                "POST /api/dms",
                "403 Forbidden",
                r#"{"error":"raw","code":"dm_not_accepted"}"#,
            ),
            (
                "POST /api/dms",
                "403 Forbidden",
                r#"{"error":"raw","code":"dm_blocked"}"#,
            ),
            (
                "POST /api/dms/dm0000000003/accept",
                "200 OK",
                r#"{"id":"dm0000000003","peer":{"id":"stranger0001","username":"jordan","displayName":"Jordan","avatarId":412},"lastSeq":"1","readSeq":"0","status":"accepted","blocked":false}"#,
            ),
            ("POST /api/dms/dm0000000003/decline", "204 No Content", ""),
            ("PUT /api/blocks/member000001", "204 No Content", ""),
            ("DELETE /api/blocks/member000001", "204 No Content", ""),
            (
                "GET /api/blocks",
                "200 OK",
                r#"{"blocks":[{"id":"member000001","username":"maya","displayName":"Maya","avatarId":null}]}"#,
            ),
            (
                "GET /api/account/privacy",
                "200 OK",
                r#"{"directMessages":"anyone"}"#,
            ),
            (
                "PUT /api/account/privacy",
                "200 OK",
                r#"{"directMessages":"nobody"}"#,
            ),
            (
                "POST /api/dms/lookup",
                "200 OK",
                r#"{"id":"stranger0001","username":"jordan","displayName":"Jordan","avatarId":412}"#,
            ),
            (
                "POST /api/dms/lookup",
                "404 Not Found",
                r#"{"error":"Person not found"}"#,
            ),
            (
                "POST /api/dms/groups",
                "200 OK",
                r#"{"id":"grp0000000001","group":{"name":null,"title":"Maya, Alex","ownerId":"me","members":[{"id":"me","username":"you","displayName":"You","admin":false},{"id":"maya","username":"maya","displayName":"Maya","admin":false},{"id":"alex","username":"alex","displayName":"Alex","admin":false}]},"lastSeq":"0","readSeq":"0","unreadCount":0,"status":"accepted","blocked":false,"reused":false}"#,
            ),
            (
                "POST /api/dms/groups",
                "403 Forbidden",
                r#"{"error":"you can add people you already have a DM with","code":"group_not_allowed"}"#,
            ),
            (
                "PATCH /api/dms/grp0000000001/group",
                "200 OK",
                r#"{"id":"grp0000000001","group":{"name":null,"title":"Maya, Alex","ownerId":"me","members":[{"id":"me","username":"you","displayName":"You","admin":false},{"id":"maya","username":"maya","displayName":"Maya","admin":false},{"id":"alex","username":"alex","displayName":"Alex","admin":false}]},"lastSeq":"0","readSeq":"0","unreadCount":0,"status":"accepted","blocked":false,"reused":false}"#,
            ),
            (
                "POST /api/dms/grp0000000001/members",
                "200 OK",
                r#"{"id":"grp0000000001","group":{"name":null,"title":"Maya, Alex","ownerId":"me","members":[{"id":"me","username":"you","displayName":"You","admin":false},{"id":"maya","username":"maya","displayName":"Maya","admin":false},{"id":"alex","username":"alex","displayName":"Alex","admin":false}]},"lastSeq":"0","readSeq":"0","unreadCount":0,"status":"accepted","blocked":false,"reused":false}"#,
            ),
            (
                "DELETE /api/dms/grp0000000001/members/me",
                "204 No Content",
                "",
            ),
            (
                "GET /api/account/typing-status",
                "200 OK",
                r#"{"emojis":["🦆","💯"],"verb":"yapping"}"#,
            ),
            (
                "PUT /api/account/typing-status",
                "200 OK",
                r#"{"emojis":[],"verb":null}"#,
            ),
            (
                "PUT /api/account/typing-status",
                "400 Bad Request",
                r#"{"error":"keep it to 24 characters"}"#,
            ),
        ];
        let worker = std::thread::spawn(move || {
            let mut bodies = Vec::new();
            for (expected, status, body) in exchanges {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(request, format!("{expected} HTTP/1.1\r\n"));
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut sent = vec![0; length];
                std::io::Read::read_exact(&mut reader, &mut sent).unwrap();
                bodies.push(String::from_utf8(sent).unwrap());
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            bodies
        });
        let refused = api.create_direct("account", "jordan").unwrap_err();
        assert_eq!(
            refused.message,
            "This person isn't accepting direct messages."
        );
        assert_eq!(refused.code.as_deref(), Some("dm_not_accepted"));
        let blocked = api.create_direct("account", "jordan").unwrap_err();
        assert_eq!(
            blocked.message,
            "You blocked this person. Unblock them to message them."
        );
        let accepted = api.accept_direct("account", "dm0000000003").unwrap();
        assert_eq!(accepted.status, crate::model::DirectStatus::Accepted);
        api.decline_direct("account", "dm0000000003").unwrap();
        api.set_block("account", "member000001", true).unwrap();
        api.set_block("account", "member000001", false).unwrap();
        assert_eq!(api.blocks("account").unwrap().blocks[0].username, "maya");
        assert_eq!(api.privacy("account").unwrap().direct_messages, "anyone");
        assert_eq!(
            api.save_privacy("account", "nobody")
                .unwrap()
                .direct_messages,
            "nobody"
        );
        let person = api.lookup_direct("account", "jordan").unwrap();
        assert_eq!(person.username, "jordan");
        assert_eq!(person.display_name, "Jordan");
        assert_eq!(person.avatar_id, Some(412));
        assert!(api.lookup_direct("account", "unknown").is_err());
        let both = ["maya".to_owned(), "alex".to_owned()];
        let group = api.create_group("account", &both, false).unwrap();
        assert_eq!(group.title(), "Maya, Alex");
        assert!(group.peer.is_none());
        let refused = api.create_group("account", &both, true).unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("group_not_allowed"));
        assert_eq!(
            refused.message,
            "You can add people you already have a DM with."
        );
        api.rename_group("account", "grp0000000001", Some("  "))
            .unwrap();
        api.add_group_members("account", "grp0000000001", &both[..1])
            .unwrap();
        api.remove_group_member("account", "grp0000000001", "me")
            .unwrap();
        let status = api.typing_status("account").unwrap();
        assert_eq!(status.emojis, ["🦆", "💯"]);
        assert_eq!(status.verb.as_deref(), Some("yapping"));
        assert_eq!(
            api.save_typing_status("account", &crate::model::TypingStatus::default())
                .unwrap(),
            crate::model::TypingStatus::default()
        );
        let long = crate::model::TypingStatus {
            emojis: vec!["🦆".into(), "🦆".into()],
            verb: Some("a".repeat(25)),
        };
        assert!(api.save_typing_status("account", &long).is_err());
        let bodies = worker.join().unwrap();
        assert_eq!(bodies[17], r#"{"emojis":[],"verb":null}"#);
        assert_eq!(
            bodies[18],
            format!(r#"{{"emojis":["🦆","🦆"],"verb":"{}"}}"#, "a".repeat(25))
        );
        assert_eq!(bodies[11], r#"{"new":false,"usernames":["maya","alex"]}"#);
        assert_eq!(bodies[12], r#"{"new":true,"usernames":["maya","alex"]}"#);
        assert_eq!(bodies[13], r#"{"name":null}"#, "a blank name clears it");
        assert_eq!(bodies[14], r#"{"usernames":["maya"]}"#);
        assert_eq!(bodies[9], r#"{"username":"jordan"}"#);
        assert_eq!(bodies[10], r#"{"username":"unknown"}"#);
        assert_eq!(bodies[0], r#"{"username":"jordan"}"#);
        assert_eq!(bodies[8], r#"{"directMessages":"nobody"}"#);
    }

    #[test]
    fn delete_message_sends_chat_and_account_auth_and_returns_the_tombstone() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let tombstone = r#"{"id":"m1","channelId":"c1","seq":"3","createdAt":"2026-10-18T09:00:00Z","clientMessageId":"k","author":{"id":"u","name":"User","isGuest":false},"content":{"version":1,"type":"text","text":""},"revision":2,"editedAt":"2026-10-18T09:05:00Z","editSeq":"9","attachmentsSeq":"9","deletedAt":"2026-10-18T09:05:00Z"}"#;
        let worker = std::thread::spawn(move || {
            for (status, body) in [
                ("200 OK", tombstone.to_owned()),
                (
                    "403 Forbidden",
                    r#"{"error":"only the author can delete this message"}"#.into(),
                ),
                (
                    "200 OK",
                    tombstone.replace(r#","deletedAt":"2026-10-18T09:05:00Z""#, ""),
                ),
            ] {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(
                    request,
                    "DELETE /api/chat/channels/c1/messages/m1 HTTP/1.1\r\n"
                );
                let (mut chat, mut account, mut length) = (false, false, 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    chat |= lower == "x-caper-chat-token: chat\r\n";
                    account |= lower == "authorization: bearer account\r\n";
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                assert!(chat && account, "authorized exactly like an edit");
                assert_eq!(length, 0, "no body");
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let deleted = api
            .delete_message(Some("account"), "chat", "c1", "m1")
            .unwrap();
        assert!(deleted.is_deleted());
        assert_eq!(deleted.revision, 2);
        assert!(deleted.content.text.is_empty());
        let refused = api
            .delete_message(Some("account"), "chat", "c1", "m1")
            .unwrap_err();
        assert_eq!(refused.status.map(|status| status.as_u16()), Some(403));
        assert_eq!(refused.message, "Only the author can delete this message.");
        assert!(
            api.delete_message(Some("account"), "chat", "c1", "m1")
                .is_err(),
            "a snapshot that is not a tombstone is refused"
        );
        worker.join().unwrap();
    }
}

/// Where Mark unread moves the read position back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnreadTarget {
    Channel { space: String, channel: String },
    Direct { conversation: String },
    Thread { channel: String, root: String },
}
