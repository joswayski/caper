//! The space permission bits the API checks. The full list, and how each
//! account's bits are resolved, is in docs/media.md ("Space permissions") and
//! the `space_permissions` and `channel_permissions` SQL functions.

/// Every permission, and private channels without a grant.
pub(crate) const ADMINISTRATOR: i64 = 1 << 16;
/// Name, icon and the join-message channel.
pub(crate) const MANAGE_SPACE: i64 = 1 << 17;
/// Who can read private channels.
pub(crate) const MANAGE_ROLES: i64 = 1 << 18;
/// Create, edit, order and delete channels and categories.
pub(crate) const MANAGE_CHANNELS: i64 = 1 << 19;
/// Read invite links, pending invitations and private-channel grants without
/// changing them.
pub(crate) const VIEW_SETTINGS: i64 = 1 << 20;
/// Invite links and invitations by username.
pub(crate) const CREATE_INVITES: i64 = 1 << 22;
/// Revoke and regenerate invite links, the vanity link, and pending invitations.
pub(crate) const MANAGE_INVITES: i64 = 1 << 23;
/// Remove a member, which also bars them from rejoining by link.
pub(crate) const REMOVE_MEMBERS: i64 = 1 << 24;
/// Add custom emoji, and rename or remove the ones you added.
#[allow(dead_code)] // Checked by the custom emoji endpoints.
pub(crate) const CREATE_EXPRESSIONS: i64 = 1 << 25;
/// Rename or remove anyone's custom emoji.
#[allow(dead_code)] // Checked by the custom emoji endpoints.
pub(crate) const MANAGE_EXPRESSIONS: i64 = 1 << 26;

/// What the space owner holds: every bit a JSON number keeps exactly.
pub(crate) const ALL: i64 = (1 << 53) - 1;
