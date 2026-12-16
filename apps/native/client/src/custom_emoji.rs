//! Custom emoji (docs/media.md "Custom emoji"): pictures a space's members
//! uploaded and named, used as reactions anywhere in Caper. A reaction
//! stores `custom:{id}`; snapshots carry `custom: {id, name, emojiAsset,
//! emojiUrl}` so any reader can draw it. This keeps the picker's catalog
//! (`GET /api/emojis`), the details optimistic reactions draw with, the
//! naming rules, and preparing, uploading, naming, renaming and removing
//! emoji. Drawing stays in each client, through its picture cache
//! ([`crate::pictures::decode_whole`], keyed by `emojiAsset`).

use crate::api::{Api, ApiError};
use crate::model::Reaction;
use crate::pictures::{self, Prepared};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

pub const PREFIX: &str = "custom:";
/// Uploads are prepared to fit these; the API refuses more.
pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_EDGE: u32 = 256;
/// Stills and shrunk GIFs are at most this edge.
pub const EDGE: u32 = 128;
/// A custom emoji's size in a reaction chip, in px: larger than a standard
/// emoji's 18, since custom pictures carry detail and often a margin.
pub const CHIP_SIZE: i32 = 22;
/// A still steps down through these edges until it fits [`MAX_BYTES`].
const STILL_EDGES: [u32; 3] = [EDGE, 96, 64];

pub const TITLE: &str = "Add emoji";
pub const DESCRIPTION: &str = "Everyone in the space can react with it in that space.";
pub const DESCRIPTION_SHARED: &str = "Everyone in the space can react with it, anywhere in Caper.";
pub const CHOOSE_STEP: &str = "Picture";
pub const CHOOSE_HINT: &str = "Square images with transparent backgrounds work best. Larger images are resized automatically.";
pub const NAME_STEP: &str = "Name";
pub const SPACE_STEP: &str = "Space";
pub const NAME_PLACEHOLDER: &str = "party_parrot";
pub const NAME_RULE: &str = "Use 2–32 letters, numbers or underscores.";
pub const CHOOSE_FIRST: &str = "Choose a picture first.";
pub const NO_SPACE: &str = "You can’t add emoji to any of your spaces.";
pub const NOT_ALLOWED: &str = "You can’t add emoji to that space.";
pub const ANIMATION_LIMIT: &str =
    "Animated WebP and PNG emoji can be up to 256 KB and 256 × 256. Try a GIF or a still image.";
pub const GIF_TOO_LARGE: &str = "That GIF is too large for an emoji. Try a shorter one.";
pub const TOO_LARGE: &str = "That image is too large. Try a smaller one.";
pub const RATE_LIMITED: &str = "You’ve added a lot of emoji today. Try again tomorrow.";
pub const UNREADABLE_FILE: &str = "Couldn’t open that picture. Try another one.";
/// Manage space → Emoji.
pub const SECTION_TITLE: &str = "Emoji";
pub const SECTION_DESCRIPTION: &str = "Custom emoji that members can react with in this space.";
pub const SECTION_DESCRIPTION_SHARED: &str =
    "Custom emoji that members can react with anywhere in Caper.";
pub const SHARING_LABEL: &str = "Let members use this space\u{2019}s emoji in other spaces and DMs";
pub const SECTION_EMPTY: &str = "No custom emoji yet.";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomEmoji {
    pub id: String,
    pub name: String,
    /// Stable image ID: the display cache key.
    pub emoji_asset: String,
    /// Signed CDN URL for `emoji_asset`, re-signed daily.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji_url: Option<String>,
}

impl CustomEmoji {
    fn usable(&self) -> bool {
        !self.id.is_empty() && !self.emoji_asset.is_empty()
    }

    /// `custom:{id}`, what a reaction stores.
    pub fn key(&self) -> String {
        key(&self.id)
    }

    /// `:name:`, what labels and screen readers call it.
    pub fn label(&self) -> String {
        format!(":{}:", self.name)
    }

    /// The picture to draw, for the client's picture cache.
    pub fn source(&self) -> Option<pictures::Source<'_>> {
        (!self.emoji_asset.is_empty()).then(|| pictures::Source {
            asset: &self.emoji_asset,
            url: self.emoji_url.as_deref().filter(|url| !url.is_empty()),
        })
    }
}

/// A `custom` field: absent, `null` or malformed all read as `None`, so an
/// odd server never fails a whole snapshot.
pub fn lenient<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<CustomEmoji>, D::Error> {
    Ok(Option::<Value>::deserialize(deserializer)?
        .and_then(|value| serde_json::from_value::<CustomEmoji>(value).ok())
        .filter(CustomEmoji::usable))
}

fn lenient_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<CustomEmoji>, D::Error> {
    Ok(Option::<Vec<Value>>::deserialize(deserializer)?
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| serde_json::from_value::<CustomEmoji>(value).ok())
        .filter(CustomEmoji::usable)
        .collect())
}

pub fn key(id: &str) -> String {
    format!("{PREFIX}{id}")
}

pub fn is_custom(emoji: &str) -> bool {
    emoji.starts_with(PREFIX)
}

/// The details to draw a reaction with: the snapshot's, else the catalog's
/// (an optimistic reaction starting a group). `None` for a standard emoji.
pub fn of(reaction: &Reaction) -> Option<CustomEmoji> {
    if !is_custom(&reaction.emoji) {
        return None;
    }
    reaction.custom.clone().or_else(|| known(&reaction.emoji))
}

/// What a label, tooltip or screen reader calls a reaction: the emoji
/// itself, or `:name:` for a custom one (`:custom emoji:` when unknown).
pub fn label(emoji: &str, custom: Option<&CustomEmoji>) -> String {
    if !is_custom(emoji) {
        return emoji.to_owned();
    }
    match custom.cloned().or_else(|| known(emoji)) {
        Some(custom) => custom.label(),
        None => ":custom emoji:".into(),
    }
}

/// The name a summary uses ("reacted with :name:"): a custom emoji's
/// current name (the who-reacted list's when loaded), else the catalog's.
pub fn summary_name(reaction: &Reaction, groups: &[crate::model::ReactorGroup]) -> Option<String> {
    if !is_custom(&reaction.emoji) {
        return crate::emoji::name(&reaction.emoji).map(str::to_owned);
    }
    Some(
        groups
            .iter()
            .find(|group| group.emoji == reaction.emoji)
            .and_then(|group| group.custom.clone())
            .or_else(|| of(reaction))
            .map_or_else(|| "custom emoji".into(), |custom| custom.name),
    )
}

/// `party_parrot` from `Party Parrot!.gif`; empty when nothing usable is left.
pub fn suggested_name(filename: &str) -> String {
    let stem = match filename.rfind('.') {
        Some(dot) => &filename[..dot],
        None => filename,
    };
    let mut name = String::new();
    let mut gap = false;
    for character in stem.to_lowercase().chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_' {
            name.push(character);
            gap = false;
        } else if !gap {
            name.push('_');
            gap = true;
        }
    }
    name.trim_matches('_').chars().take(32).collect()
}

/// Web's `typedEmojiName`, a name as typed (like `normalize_channel`):
/// lowercased, each run of white space or dashes one underscore, then only
/// `a`–`z`, digits and single underscores, without a leading underscore (a
/// trailing one stays while typing), at most 32.
pub fn typed_name(value: &str) -> String {
    let mut output = String::new();
    for character in value.to_lowercase().chars() {
        let character = if character == '-' || crate::names::web_space(character) {
            '_'
        } else {
            character
        };
        if character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || (character == '_' && !output.is_empty() && !output.ends_with('_'))
        {
            output.push(character);
        }
    }
    output.truncate(32);
    output
}

/// The name to send: trimmed, without the colons or underscores around it,
/// lowercased.
pub fn normalized_name(value: &str) -> String {
    value.trim().trim_matches([':', '_']).to_lowercase()
}

/// 2–32 lowercase letters, digits or underscores.
pub fn valid_name(name: &str) -> bool {
    (2..=32).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

// ---- Catalog ----------------------------------------------------------------

/// One of your spaces in the picker: its emoji, sharing setting, and whether you may add more.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmojiSpace {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon_asset: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub can_create: bool,
    #[serde(default)]
    pub emoji_sharing: bool,
    #[serde(default, deserialize_with = "lenient_list")]
    pub emojis: Vec<CustomEmoji>,
}

impl EmojiSpace {
    /// The picker tab's text when the space has no icon.
    pub fn initial(&self) -> String {
        self.name
            .chars()
            .next()
            .map(|first| first.to_uppercase().collect())
            .unwrap_or_default()
    }
}

#[derive(Default)]
struct Store {
    spaces: Option<Vec<EmojiSpace>>,
    /// `custom:{id}` → the emoji, from the catalog and emoji just added.
    known: BTreeMap<String, CustomEmoji>,
}

static STORE: Mutex<Store> = Mutex::new(Store {
    spaces: None,
    known: BTreeMap::new(),
});

fn store<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    f(&mut STORE.lock().unwrap_or_else(PoisonError::into_inner))
}

fn remember_in(store: &mut Store, emoji: &CustomEmoji) {
    let key = emoji.key();
    let previous = store.known.get(&key).and_then(|e| e.emoji_url.clone());
    let mut emoji = emoji.clone();
    if emoji.emoji_url.as_deref().is_none_or(str::is_empty) {
        emoji.emoji_url = previous;
    }
    store.known.insert(key, emoji);
}

/// Keeps an emoji's details so an optimistic reaction can draw it before
/// the server answers, keeping a URL already known when this one has none.
pub fn remember(emoji: &CustomEmoji) {
    store(|store| remember_in(store, emoji));
}

pub fn known(key: &str) -> Option<CustomEmoji> {
    store(|store| store.known.get(key).cloned())
}

/// Your spaces' emoji as last loaded; `None` before the first load.
pub fn catalog() -> Option<Vec<EmojiSpace>> {
    store(|store| store.spaces.clone())
}

/// A load of `GET /api/emojis` arrived.
pub fn set_catalog(spaces: Vec<EmojiSpace>) {
    store(|store| {
        for emoji in spaces.iter().flat_map(|space| &space.emojis) {
            remember_in(store, emoji);
        }
        store.spaces = Some(spaces);
    });
}

/// Puts a just-added emoji into the catalog at once, ahead of the next load.
pub fn add_to_catalog(space: &str, emoji: &CustomEmoji) {
    store(|store| {
        remember_in(store, emoji);
        if let Some(entry) = store
            .spaces
            .iter_mut()
            .flatten()
            .find(|entry| entry.id == space)
            && !entry.emojis.iter().any(|item| item.id == emoji.id)
        {
            entry.emojis.push(emoji.clone());
        }
    });
}

/// Updates a space's emoji sharing flag in the local catalog at once.
pub fn set_catalog_sharing(space: &str, emoji_sharing: bool) {
    store(|store| {
        if let Some(entry) = store
            .spaces
            .iter_mut()
            .flatten()
            .find(|entry| entry.id == space)
        {
            entry.emoji_sharing = emoji_sharing;
        }
    });
}

/// Signed out: the catalog belonged to that account.
pub fn clear() {
    store(|store| *store = Store::default());
}

/// The picker's custom categories for `here` (`None` in DMs): spaces with
/// emoji that can be used to start a new reaction here, in rail order.
pub fn picker_spaces<'a>(spaces: &'a [EmojiSpace], here: Option<&str>) -> Vec<&'a EmojiSpace> {
    spaces
        .iter()
        .filter(|space| {
            !space.emojis.is_empty() && (space.emoji_sharing || here == Some(space.id.as_str()))
        })
        .collect()
}

/// Spaces you may add emoji to (used by Add emoji).
pub fn creatable(spaces: &[EmojiSpace]) -> Vec<&EmojiSpace> {
    spaces.iter().filter(|space| space.can_create).collect()
}

/// Spaces you may add emoji to from a reaction picker in `here` (`None` in DMs).
pub fn picker_creatable<'a>(spaces: &'a [EmojiSpace], here: Option<&str>) -> Vec<&'a EmojiSpace> {
    spaces
        .iter()
        .filter(|space| {
            space.can_create && (space.emoji_sharing || here == Some(space.id.as_str()))
        })
        .collect()
}

/// Where a reaction picker's Add emoji puts the emoji: the space the
/// message is in (`here`), else the space whose emoji show (`shown`),
/// else the single creatable space usable here.
pub fn add_space(spaces: &[EmojiSpace], here: Option<&str>, shown: Option<&str>) -> Option<String> {
    if let Some(id) = [here, shown].into_iter().flatten().find_map(|id| {
        spaces
            .iter()
            .find(|space| space.id == id && space.can_create)
            .map(|space| space.id.clone())
    }) {
        return Some(id);
    }
    let usable = picker_creatable(spaces, here);
    (usable.len() == 1).then(|| usable[0].id.clone())
}

/// Custom emoji whose name contains `query` (trimmed, lowercased), with
/// underscores also read as spaces, in catalog order.
pub fn search<'a>(spaces: &'a [EmojiSpace], query: &str) -> Vec<&'a CustomEmoji> {
    search_with_semantic(spaces, query, &[])
}

/// Lexical custom emoji matches first, followed by server-returned semantic
/// custom emoji IDs not already shown (matching web's ReactionPicker order).
pub fn search_with_semantic<'a>(
    spaces: &'a [EmojiSpace],
    query: &str,
    semantic_ids: &[String],
) -> Vec<&'a CustomEmoji> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for emoji in spaces.iter().flat_map(|space| &space.emojis) {
        if (emoji.name.contains(&query) || emoji.name.replace('_', " ").contains(&query))
            && seen.insert(emoji.id.as_str())
        {
            out.push(emoji);
        }
    }
    if !semantic_ids.is_empty() {
        for id in semantic_ids {
            if seen.contains(id.as_str()) {
                continue;
            }
            if let Some(emoji) = spaces
                .iter()
                .flat_map(|space| &space.emojis)
                .find(|emoji| emoji.id == *id)
                && seen.insert(emoji.id.as_str())
            {
                out.push(emoji);
            }
        }
    }
    out
}

// ---- A space's emoji (Manage space → Emoji) ----------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Creator {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SpaceEmoji {
    pub id: String,
    pub name: String,
    pub emoji_asset: String,
    #[serde(default)]
    pub emoji_url: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub creator: Creator,
}

impl SpaceEmoji {
    pub fn emoji(&self) -> CustomEmoji {
        CustomEmoji {
            id: self.id.clone(),
            name: self.name.clone(),
            emoji_asset: self.emoji_asset.clone(),
            emoji_url: self.emoji_url.clone(),
        }
    }

    /// "Added by Alex", else their username, else "a former member".
    pub fn added_by(&self) -> String {
        let named = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let who = named(&self.creator.display_name)
            .or_else(|| named(&self.creator.username))
            .unwrap_or_else(|| "a former member".into());
        format!("Added by {who}")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpaceEmojiList {
    pub emojis: Vec<SpaceEmoji>,
    pub can_create: bool,
    pub can_manage: bool,
    pub emoji_sharing: bool,
}

impl<'de> Deserialize<'de> for SpaceEmojiList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire {
            emojis: Vec<Value>,
            #[serde(default)]
            can_create: bool,
            #[serde(default)]
            can_manage: bool,
            #[serde(default)]
            emoji_sharing: bool,
        }
        let wire = Wire::deserialize(deserializer)?;
        Ok(Self {
            emojis: wire
                .emojis
                .into_iter()
                .filter_map(|value| serde_json::from_value::<SpaceEmoji>(value).ok())
                .filter(|emoji| !emoji.id.is_empty() && !emoji.emoji_asset.is_empty())
                .collect(),
            can_create: wire.can_create,
            can_manage: wire.can_manage,
            emoji_sharing: wire.emoji_sharing,
        })
    }
}

impl SpaceEmojiList {
    /// Rename and remove: anyone's with `canManage`, your own with `canCreate`.
    pub fn editable(&self, emoji: &SpaceEmoji, self_id: Option<&str>) -> bool {
        self.can_manage || (self.can_create && self_id == Some(emoji.creator.id.as_str()))
    }
}

/// `GET /api/emojis`'s body. Spaces that don't parse are left out.
pub(crate) fn parse_spaces(body: &Value) -> Option<Vec<EmojiSpace>> {
    Some(
        body["spaces"]
            .as_array()?
            .iter()
            .filter_map(|space| serde_json::from_value(space.clone()).ok())
            .collect(),
    )
}

// ---- Preparing an upload ----------------------------------------------------

/// Where a `width` × `height` image sits, whole, in a square of at most
/// `edge` px: never scaled up, centred, the square as small as it can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub side: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

pub fn fit(width: u32, height: u32, edge: u32) -> Fit {
    let long = width.max(height).max(1);
    let scale = (f64::from(edge) / f64::from(long)).min(1.0);
    let w = ((f64::from(width) * scale).round() as u32).max(1);
    let h = ((f64::from(height) * scale).round() as u32).max(1);
    let side = w.max(h);
    Fit {
        side,
        x: (side - w) / 2,
        y: (side - h) / 2,
        width: w,
        height: h,
    }
}

/// Whether an animation or GIF can upload byte for byte as an emoji.
pub fn fits_unchanged(size: usize, width: u32, height: u32) -> bool {
    size <= MAX_BYTES && (1..=MAX_EDGE).contains(&width) && (1..=MAX_EDGE).contains(&height)
}

/// Prepares picked bytes so the upload always fits: GIFs unchanged when
/// small enough, else centre-cropped and shrunk to 128 px (then fewer
/// frames) within 256 KB; animated WebP/APNG unchanged only within the
/// limits; stills fitted whole within 128 px on a transparent square,
/// WebP (PNG where it fails), stepping down to 96 and 64 px until they fit.
pub fn prepare(bytes: Vec<u8>) -> Result<Prepared, String> {
    if let Some(content_type) = pictures::animated_format(&bytes) {
        let (width, height) = pictures::animated_dimensions(&bytes).ok_or(pictures::INVALID)?;
        if !fits_unchanged(bytes.len(), width, height) {
            return Err(ANIMATION_LIMIT.into());
        }
        return Ok(Prepared {
            bytes,
            content_type,
            width,
            height,
        });
    }
    if pictures::is_gif(&bytes) {
        let (width, height) = pictures::gif_dimensions(&bytes)
            .filter(|(width, height)| *width > 0 && *height > 0)
            .ok_or(pictures::INVALID)?;
        if fits_unchanged(bytes.len(), width, height) {
            return Ok(Prepared {
                bytes,
                content_type: "image/gif",
                width,
                height,
            });
        }
        return pictures::shrink_gif_within(&bytes, MAX_BYTES, EDGE)
            .map_err(|_| GIF_TOO_LARGE.to_owned());
    }
    let Some((image, _)) = crate::compress::decode_upright(&bytes) else {
        return Err(if bytes.get(4..8) == Some(b"ftyp") {
            pictures::UNSUPPORTED
        } else {
            pictures::UNREADABLE
        }
        .into());
    };
    if image.width() == 0 || image.height() == 0 {
        return Err(pictures::INVALID.into());
    }
    let rgba = image.to_rgba8();
    for edge in STILL_EDGES {
        let fit = fit(rgba.width(), rgba.height(), edge);
        let scaled = if (fit.width, fit.height) == rgba.dimensions() {
            rgba.clone()
        } else {
            image::imageops::resize(
                &rgba,
                fit.width,
                fit.height,
                image::imageops::FilterType::Lanczos3,
            )
        };
        let mut canvas = image::RgbaImage::new(fit.side, fit.side);
        image::imageops::overlay(&mut canvas, &scaled, i64::from(fit.x), i64::from(fit.y));
        let encoded =
            crate::compress::encode_lossy_webp(canvas.as_raw(), fit.side, fit.side, true, 90, None)
                .map(|bytes| (bytes, "image/webp"))
                .or_else(|_| png(&canvas).map(|bytes| (bytes, "image/png")));
        if let Ok((bytes, content_type)) = encoded
            && bytes.len() <= MAX_BYTES
        {
            return Ok(Prepared {
                bytes,
                content_type,
                width: fit.side,
                height: fit.side,
            });
        }
    }
    Err(TOO_LARGE.into())
}

fn png(image: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(bytes.into_inner())
}

/// `POST /api/assets` for an emoji in `space`, like a space icon's.
pub fn reservation(space: &str, prepared: &Prepared) -> Value {
    let extension = match prepared.content_type {
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/png" => "png",
        _ => "jpg",
    };
    json!({
        "purpose": "emoji",
        "spaceId": space,
        "filename": format!("emoji.{extension}"),
        "contentType": prepared.content_type,
        "byteSize": prepared.bytes.len(),
        "width": prepared.width,
        "height": prepared.height,
    })
}

/// The API's picture errors as sentences, with the emoji wording for a
/// space you can't add to and the emoji daily limit.
pub fn upload_message(status: Option<u16>, code: Option<&str>, message: &str) -> String {
    match (code, status) {
        (Some("picture_rate_limited"), _) | (_, Some(429)) => RATE_LIMITED.into(),
        (_, Some(404)) => NOT_ALLOWED.into(),
        _ => {
            pictures::failure(
                status,
                code,
                message,
                &pictures::Target::SpaceIcon(String::new()),
            )
            .message
        }
    }
}

/// Naming, renaming and removing errors as sentences.
pub fn emoji_message(error: &ApiError, fallback: &str) -> String {
    match (
        error.code.as_deref(),
        error.status.map(|status| status.as_u16()),
    ) {
        (Some("emoji_name_taken"), _) => "This space already has an emoji with that name.".into(),
        (Some("emoji_name_invalid"), _) => NAME_RULE.into(),
        (_, Some(404)) => NOT_ALLOWED.into(),
        (_, None) => error.message.clone(),
        _ if error.message.is_empty() => fallback.into(),
        _ => error.message.clone(),
    }
}

// ---- Running operations off the UI thread -----------------------------------

/// What `Command::Emoji` does.
#[derive(Clone, Debug)]
pub enum Operation {
    /// `GET /api/emojis`, when a reaction picker or Add emoji opens.
    Catalog,
    /// `GET /api/emojis/search`, semantic + shortcode search for reaction pickers.
    Search {
        query: String,
        space: Option<String>,
    },
    /// `GET /api/spaces/{space}/emojis`, for its settings.
    Space(String),
    /// Read and prepare a picked file; `animate` decodes the preview's frames.
    Prepare {
        request: u64,
        path: std::path::PathBuf,
        animate: bool,
    },
    /// Upload `picture` (unless `uploaded` already holds it) and name it.
    Add {
        space: String,
        picture: Arc<Prepared>,
        uploaded: Option<String>,
        name: String,
    },
    Rename {
        space: String,
        id: String,
        name: String,
    },
    Remove {
        space: String,
        id: String,
    },
    SetSharing {
        space: String,
        emoji_sharing: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Picked {
    pub picture: Arc<Prepared>,
    /// The prepared picture decoded whole, for the preview.
    pub preview: Option<pictures::Frames>,
    /// The name suggested from the file's name.
    pub name: String,
}

#[derive(Debug)]
pub enum Outcome {
    Catalog(Result<Vec<EmojiSpace>, String>),
    /// Semantic custom emoji IDs matching `query`.
    Search {
        query: String,
        ids: Vec<String>,
    },
    Space {
        space: String,
        result: Result<SpaceEmojiList, String>,
    },
    Prepared {
        request: u64,
        result: Result<Picked, String>,
    },
    /// `uploaded` is the upload to keep for another try (a taken name).
    Added {
        space: String,
        uploaded: Option<String>,
        result: Result<CustomEmoji, String>,
    },
    /// A rename or removal finished.
    Changed {
        space: String,
        result: Result<(), String>,
    },
}

/// Runs `operation` (blocking).
pub fn run(api: &Api, token: &str, operation: Operation) -> Outcome {
    match operation {
        Operation::Catalog => Outcome::Catalog(
            api.emoji_spaces(token)
                .map_err(|_| "Custom emoji are unavailable.".to_owned()),
        ),
        Operation::Search { query, space } => {
            let ids = api
                .search_custom_emojis(token, &query, space.as_deref(), 24)
                .map(|hits| hits.into_iter().map(|hit| hit.id).collect())
                .unwrap_or_default();
            Outcome::Search { query, ids }
        }
        Operation::Space(space) => Outcome::Space {
            result: api
                .space_emojis(token, &space)
                .map_err(|error| emoji_message(&error, "Emoji are unavailable.")),
            space,
        },
        Operation::Prepare {
            request,
            path,
            animate,
        } => Outcome::Prepared {
            request,
            result: pick(&path, animate),
        },
        Operation::Add {
            space,
            picture,
            uploaded,
            name,
        } => {
            let asset = match uploaded {
                Some(asset) => asset,
                None => match upload(api, token, &space, &picture) {
                    Ok(asset) => asset,
                    Err(message) => {
                        return Outcome::Added {
                            space,
                            uploaded: None,
                            result: Err(message),
                        };
                    }
                },
            };
            let result = api
                .create_emoji(token, &space, &asset, &name)
                .map_err(|error| emoji_message(&error, "Couldn’t save your emoji. Try again."));
            if let Ok(emoji) = &result {
                add_to_catalog(&space, emoji);
            }
            Outcome::Added {
                space,
                uploaded: Some(asset),
                result,
            }
        }
        Operation::Rename { space, id, name } => Outcome::Changed {
            result: api
                .rename_emoji(token, &space, &id, &name)
                .map(|emoji| remember(&emoji))
                .map_err(|error| emoji_message(&error, "Couldn’t rename your emoji. Try again.")),
            space,
        },
        Operation::Remove { space, id } => Outcome::Changed {
            result: api
                .remove_emoji(token, &space, &id)
                .map_err(|error| emoji_message(&error, "Couldn’t remove that emoji. Try again.")),
            space,
        },
        Operation::SetSharing {
            space,
            emoji_sharing,
        } => {
            let result = api
                .set_emoji_sharing(token, &space, emoji_sharing)
                .map(|saved| set_catalog_sharing(&space, saved))
                .map_err(|error| emoji_message(&error, "Couldn’t save your changes. Try again."));
            Outcome::Changed { space, result }
        }
    }
}

fn pick(path: &std::path::Path, animate: bool) -> Result<Picked, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|_| UNREADABLE_FILE.to_owned())?;
    let mut bytes = Vec::new();
    file.take(pictures::MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE_FILE.to_owned())?;
    if bytes.len() as u64 > pictures::MAX_SOURCE_BYTES {
        return Err(TOO_LARGE.into());
    }
    let picture = prepare(bytes)?;
    Ok(Picked {
        preview: pictures::decode_whole(&picture.bytes, animate),
        picture: Arc::new(picture),
        name: suggested_name(
            &path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
    })
}

/// Uploads a prepared emoji to `space`; the upload's asset ID.
pub fn upload(api: &Api, token: &str, space: &str, picture: &Prepared) -> Result<String, String> {
    let (id, completed) = crate::uploads::upload_picture(
        api,
        token,
        reservation(space, picture),
        picture.bytes.clone(),
    )
    .map_err(|error| upload_message(error.status, error.code.as_deref(), &error.message))?;
    (completed["id"].as_str() == Some(id.as_str()))
        .then_some(id)
        .ok_or_else(|| "Couldn’t upload your picture. Try again.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactions_parse_custom_and_ignore_what_they_cannot_use() {
        let reactions: Vec<Reaction> = serde_json::from_value(json!([
            {"emoji": "custom:abcdefghijkl", "authorIds": ["a"],
             "custom": {"id": "abcdefghijkl", "name": "party_parrot",
                        "emojiAsset": "AAAAAAAAAAAAAAAAAAAA", "emojiUrl": "https://cdn/x"}},
            {"emoji": "custom:mmmmmmmmmmmm", "authorIds": ["a"], "custom": {"id": 5}},
            {"emoji": "custom:nnnnnnnnnnnn", "authorIds": ["a"], "custom": null},
            {"emoji": "👍", "authorIds": ["a"]}
        ]))
        .unwrap();
        let custom = reactions[0].custom.as_ref().unwrap();
        assert_eq!(custom.label(), ":party_parrot:");
        assert_eq!(custom.source().unwrap().url, Some("https://cdn/x"));
        assert!(
            reactions[1..]
                .iter()
                .all(|reaction| reaction.custom.is_none())
        );
        assert_eq!(
            label(&reactions[0].emoji, reactions[0].custom.as_ref()),
            ":party_parrot:"
        );
        assert_eq!(label("custom:zzzzzzzzzzzz", None), ":custom emoji:");
        assert_eq!(label("👍", None), "👍");
        // Saved snapshots round-trip, and standard reactions stay as they were.
        let saved = serde_json::to_value(&reactions).unwrap();
        assert_eq!(saved[3], json!({"emoji": "👍", "authorIds": ["a"]}));
        assert_eq!(
            serde_json::from_value::<Vec<Reaction>>(saved).unwrap(),
            reactions
        );
        let inbox: crate::activity::Item = serde_json::from_value(json!({
            "id": "n", "kind": "reaction", "actorName": "Ann", "body": "", "createdAt": "x",
            "unread": true, "emoji": "custom:abcdefghijkl",
            "customEmoji": {"id": "abcdefghijkl", "name": "blob", "emojiAsset": "AAAAAAAAAAAAAAAAAAAA"}
        }))
        .unwrap();
        assert_eq!(inbox.reaction_text(), ":blob:");
    }

    #[test]
    fn names_are_suggested_from_files_and_checked_like_the_api() {
        assert_eq!(suggested_name("Party Parrot!.gif"), "party_parrot");
        assert_eq!(suggested_name("__Hi--there__.png"), "hi_there");
        assert_eq!(suggested_name("übercat.webp"), "bercat");
        assert_eq!(suggested_name("archive.tar.gz"), "archive_tar");
        assert_eq!(suggested_name("..."), "");
        assert_eq!(suggested_name(&"a".repeat(40)).len(), 32);
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../../shared/names/emoji-cases.json"))
                .unwrap();
        for (kind, rule) in [
            ("typed", typed_name as fn(&str) -> String),
            ("normalized", normalized_name),
        ] {
            for case in cases[kind].as_array().unwrap() {
                let input = case["input"].as_str().unwrap();
                assert_eq!(rule(input), case["output"].as_str().unwrap(), "{input:?}");
            }
        }
        assert!(valid_name("ok") && valid_name(&"a".repeat(32)) && valid_name("a_1"));
        assert!(!valid_name("a") && !valid_name(&"a".repeat(33)));
        assert!(!valid_name("has space") && !valid_name("Caps") && !valid_name("dash-y"));
    }

    #[test]
    fn stills_fit_whole_on_a_square_never_scaled_up() {
        assert_eq!(
            fit(400, 200, 128),
            Fit {
                side: 128,
                x: 0,
                y: 32,
                width: 128,
                height: 64
            }
        );
        assert_eq!(
            fit(30, 90, 128),
            Fit {
                side: 90,
                x: 30,
                y: 0,
                width: 30,
                height: 90
            }
        );
        assert_eq!(fit(1000, 1, 64).height, 1, "never collapses to nothing");
        assert!(fits_unchanged(MAX_BYTES, 256, 1));
        assert!(!fits_unchanged(MAX_BYTES + 1, 32, 32));
        assert!(!fits_unchanged(10, 257, 32));

        let wide = image::RgbaImage::from_pixel(400, 200, image::Rgba([255, 0, 0, 255]));
        let prepared = prepare(png(&wide).unwrap()).unwrap();
        assert_eq!((prepared.width, prepared.height), (128, 128));
        let saved = image::load_from_memory(&prepared.bytes).unwrap().to_rgba8();
        assert_eq!(saved.get_pixel(64, 64)[3], 255, "the picture is whole");
        assert_eq!(saved.get_pixel(64, 4)[3], 0, "letterboxed, transparent");
        // Displayed the same way: whole, on a transparent square.
        let shown = pictures::decode_whole(&png(&wide).unwrap(), false).unwrap();
        assert_eq!(shown[0].0.size, [128, 128]);
        assert_eq!(shown[0].0.pixels[3], 0);
    }

    #[test]
    fn gifs_and_animations_prepare_within_the_emoji_limits() {
        let gif = |side: u32| {
            let mut bytes = Vec::new();
            {
                let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
                for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
                    encoder
                        .encode_frame(image::Frame::new(image::RgbaImage::from_pixel(
                            side,
                            side / 2,
                            image::Rgba(color),
                        )))
                        .unwrap();
                }
            }
            bytes
        };
        let small = gif(64);
        assert_eq!(prepare(small.clone()).unwrap().bytes, small, "unchanged");
        let big = prepare(gif(600)).unwrap();
        assert_eq!(
            (big.content_type, big.width, big.height),
            ("image/gif", 128, 128)
        );
        assert_eq!(pictures::gif_frame_count(&big.bytes), Some(2));
        let mut wide = include_bytes!("../../../../shared/pictures/two-frames.webp").to_vec();
        assert!(prepare(wide.clone()).is_ok());
        wide[24..27].copy_from_slice(&300u32.to_le_bytes()[..3]);
        assert_eq!(prepare(wide).unwrap_err(), ANIMATION_LIMIT);
        let reserved = reservation("space0000001", &big);
        assert_eq!(reserved["purpose"], "emoji");
        assert_eq!(reserved["spaceId"], "space0000001");
        assert_eq!(reserved["filename"], "emoji.gif");
    }

    #[test]
    fn catalog_feeds_search_and_optimistic_reactions() {
        let spaces = parse_spaces(&json!({"spaces": [
            {"id": "s1", "name": "Birds", "canCreate": true, "emojis": [
                {"id": "parrot000001", "name": "party_parrot", "emojiAsset": "AAAAAAAAAAAAAAAAAAAA", "emojiUrl": "https://u"},
                {"id": 3}
            ]},
            {"id": "s2", "name": "Empty", "canCreate": false, "emojis": []},
            {"name": "broken"}
        ]}))
        .unwrap();
        assert_eq!(spaces.len(), 2);
        assert_eq!(spaces[0].emojis.len(), 1, "a malformed emoji is skipped");
        assert!(!spaces[0].emoji_sharing, "emoji sharing defaults to off");
        assert_eq!(picker_spaces(&spaces, Some("s1")).len(), 1);
        assert!(
            picker_spaces(&spaces, Some("s2")).is_empty(),
            "unshared space emoji stay hidden in other spaces"
        );
        assert!(
            picker_spaces(&spaces, None).is_empty(),
            "unshared space emoji stay hidden in DMs"
        );
        let mut shared = spaces.clone();
        shared[0].emoji_sharing = true;
        assert_eq!(picker_spaces(&shared, None).len(), 1);
        assert_eq!(creatable(&spaces).len(), 1);
        assert_eq!(picker_creatable(&spaces, Some("s1")).len(), 1);
        assert!(picker_creatable(&spaces, None).is_empty());
        assert_eq!(picker_creatable(&shared, None).len(), 1);
        let mut both = spaces.clone();
        both[1].can_create = true;
        assert_eq!(
            add_space(&both, Some("s2"), Some("s1")).as_deref(),
            Some("s2"),
            "the message's space wins over the shown tab"
        );
        assert_eq!(
            add_space(&spaces, Some("s2"), Some("s1")).as_deref(),
            Some("s1"),
            "a space you can't add to gives way to the shown one"
        );
        assert_eq!(add_space(&spaces, Some("s2"), None), None);
        assert_eq!(
            search(&spaces, "Party P").len(),
            1,
            "underscores read as spaces"
        );
        assert_eq!(search(&spaces, "parrot").len(), 1);
        assert!(search(&spaces, "dog").is_empty());
        set_catalog(spaces);
        let pending = Reaction {
            emoji: "custom:parrot000001".into(),
            author_ids: vec!["me".into()],
            custom: None,
        };
        assert_eq!(of(&pending).unwrap().name, "party_parrot");
        assert_eq!(summary_name(&pending, &[]).as_deref(), Some("party_parrot"));
        // A rename without a URL keeps the one known.
        remember(&CustomEmoji {
            id: "parrot000001".into(),
            name: "parrot".into(),
            emoji_asset: "AAAAAAAAAAAAAAAAAAAA".into(),
            emoji_url: None,
        });
        let known = known("custom:parrot000001").unwrap();
        assert_eq!(
            (known.name.as_str(), known.emoji_url.as_deref()),
            ("parrot", Some("https://u"))
        );
    }

    #[test]
    fn space_lists_say_who_added_each_and_who_may_edit() {
        let list: SpaceEmojiList = serde_json::from_value(json!({
            "emojis": [
                {"id": "e1", "spaceId": "s", "name": "a", "emojiAsset": "x", "createdAt": "t",
                 "creator": {"id": "me", "username": "me", "displayName": null}},
                {"id": "e2", "spaceId": "s", "name": "b", "emojiAsset": "y", "createdAt": "t",
                 "creator": {"id": "gone", "username": null, "displayName": null}}
            ],
            "canCreate": true, "canManage": false
        }))
        .unwrap();
        assert_eq!(list.emojis[0].added_by(), "Added by me");
        assert_eq!(list.emojis[1].added_by(), "Added by a former member");
        assert!(list.editable(&list.emojis[0], Some("me")));
        assert!(!list.editable(&list.emojis[1], Some("me")));
        let managing = SpaceEmojiList {
            can_manage: true,
            ..list.clone()
        };
        assert!(managing.editable(&list.emojis[1], Some("me")));
    }
}
