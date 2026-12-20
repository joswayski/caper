//! Message media: attachment tiles, link-preview images and KLIPY GIFs,
//! fetched and decoded off the main loop and cached by key, never by URL.
//!
//! Attachment keys are their ids, so a re-signed URL reuses the texture.
//! Signed URLs refresh through `POST /api/assets/urls` shortly before they
//! expire and once after a 403/404 load (`caper_client::attachments`).
//! Link-preview images (`EMBED_KEY`) and KLIPY media (`EXTERNAL_KEY`) are
//! never signed, so a failed load is final.
//!
//! Pictures wait for their key: once it loads they are filled in place, so
//! a picture arriving never rebuilds its message row.
//!
//! Message tiles decode no larger than they show, under keys carrying their
//! size ([`Media::bind_tile`]); the viewer, the thumbnails beside text and
//! the GIF picker keep the key's own copy.

use crate::host::Signal;
use caper_client::Rgba;
use caper_client::api::Api;
use caper_client::attachments::{
    AnimationFiles, EMBED_KEY, EXTERNAL_KEY, FailureAction, FreshUrl, Refresher, needs_refresh,
    on_fetch_failure,
};
use caper_client::model::Attachment;
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

const MAX_FETCHES: usize = 4;
const MAX_FRESH: usize = 512;
const MAX_REVEALED: usize = 512;
/// Decoded pixels kept for pictures nothing shows, the least recently used
/// released first (matching `caper_client::media`). A shown picture holds its
/// own textures, so this never blanks one; a picture bound again after its
/// release downloads again.
const KEPT_BYTES: usize = 64 * 1024 * 1024;
/// The viewer's full-size stills.
const FULL_EDGE: u32 = 4_096;
/// Viewer keys: the attachment id after this prefix.
const FULL_KEY: &str = "full:";
/// Message tile keys: this, the tile's `{width}x{height}@{scale}` (DIPs and
/// its widget's scale), `:`, then the key it shows ([`Media::bind_tile`]).
const TILE_KEY: &str = "tile:";
/// Inline animations keep every frame together within this many bytes.
const ANIMATION_BYTES: usize = 32 * 1024 * 1024;

/// A decoded picture: one still, or every frame of an animation with its
/// delay.
pub type Frames = crate::animate::Frames;

/// Ephemeral reveals by presentation/message origin, then attachment ID.
pub type Revealed = HashMap<String, HashSet<String>>;

enum Entry {
    Loading,
    /// `used` orders releases: the last bind or lookup.
    Ready {
        frames: Rc<Frames>,
        used: u64,
    },
    Failed {
        url: String,
        awaiting_refresh: bool,
    },
}

pub struct Media {
    api: Api,
    signals: async_channel::Sender<Signal>,
    entries: RefCell<HashMap<String, Entry>>,
    /// Counts binds and lookups for `Entry::Ready::used`.
    uses: Cell<u64>,
    /// Pictures waiting for their key.
    waiters: RefCell<HashMap<String, Vec<glib::WeakRef<gtk::Picture>>>>,
    fresh: RefCell<BTreeMap<String, FreshUrl>>,
    fresh_order: RefCell<VecDeque<String>>,
    refresher: RefCell<Refresher>,
    retried: RefCell<BTreeSet<String>>,
    waiting: RefCell<VecDeque<(String, String)>>,
    in_flight: Cell<usize>,
    /// Fences fetches started before a sign-out.
    generation: Cell<u64>,
    /// GIF files by attachment, so a tile shown again after its frames
    /// were released, or at another size, needs no download.
    files: RefCell<AnimationFiles>,
    /// Opens the full file once its URL was refreshed.
    open_after_refresh: RefCell<Option<(String, String)>>,
    /// Revealing a forwarded copy must not expose another message's copy.
    pub revealed: RefCell<Revealed>,
    revealed_order: RefCell<VecDeque<String>>,
}

fn unsigned(key: &str) -> bool {
    let key = refresh_id(key);
    key.starts_with(EMBED_KEY) || key.starts_with(EXTERNAL_KEY)
}

/// The attachment id a key's URL is refreshed by.
fn refresh_id(key: &str) -> &str {
    let key = tile(key).map_or(key, |(_, shown)| shown);
    key.strip_prefix(FULL_KEY).unwrap_or(key)
}

/// A message tile: its size in DIPs and the scale it shows at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tile {
    size: [u32; 2],
    scale: u32,
}

fn tile_key(key: &str, Tile { size, scale }: Tile) -> String {
    format!("{TILE_KEY}{}x{}@{scale}:{key}", size[0], size[1])
}

/// A tile key's tile and the key it shows.
fn tile(key: &str) -> Option<(Tile, &str)> {
    let (tile, shown) = key.strip_prefix(TILE_KEY)?.split_once(':')?;
    let (size, scale) = tile.split_once('@')?;
    let (width, height) = size.split_once('x')?;
    let size = [width.parse().ok()?, height.parse().ok()?];
    Some((
        Tile {
            size,
            scale: scale.parse().ok()?,
        },
        shown,
    ))
}

/// The size `decode_image` gives a `width` × `height` still at `edge` (the
/// image crate's thumbnail rounding).
fn still_size(width: u32, height: u32, edge: u32) -> (u32, u32) {
    if width <= edge && height <= edge {
        return (width, height);
    }
    let ratio = (f64::from(edge) / f64::from(width)).min(f64::from(edge) / f64::from(height));
    let side = |side: u32| ((f64::from(side) * ratio).round() as u32).max(1);
    (side(width), side(height))
}

/// The size `decode_animation_at` gives an animation's frames at `edge`.
fn animation_size(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let (edge, denominator) = (u64::from(edge), u64::from(width.max(height).max(edge)));
    let side = |side: u32| (u64::from(side) * edge / denominator).max(1) as u32;
    (side(width), side(height))
}

/// How wide GTK lays out a message row's `tile` (DIPs) showing a `texture`:
/// as wide as its picture's natural width at the tile's height when that
/// is wider, so a texture's shape can widen it (measured on GTK 4.18).
fn laid_out(tile: [u32; 2], (width, height): (u32, u32)) -> u64 {
    let natural = (u64::from(tile[1]) * u64::from(width)).div_ceil(u64::from(height));
    natural.max(u64::from(tile[0]))
}

/// The long side a `width` × `height` picture decodes at for `tile`: the
/// smallest that covers its pixels (tiles crop) and lays out exactly as the
/// `THUMBNAIL_EDGE` decode inline media always used, decoded as a still or
/// an animation. That edge when the size is unknown.
fn tile_edge(size: Option<(u32, u32)>, tile: Tile) -> u32 {
    use caper_client::attachments::THUMBNAIL_EDGE;
    let Some((width, height)) = size.filter(|(width, height)| *width > 0 && *height > 0) else {
        return THUMBNAIL_EDGE;
    };
    let long = u64::from(width.max(height));
    let [pixels_wide, pixels_high] = tile.size.map(|side| u64::from(side * tile.scale));
    let cover = (long * pixels_wide)
        .div_ceil(u64::from(width))
        .max((long * pixels_high).div_ceil(u64::from(height)))
        .clamp(1, u64::from(THUMBNAIL_EDGE)) as u32;
    let same = |decoded: fn(u32, u32, u32) -> (u32, u32), edge: u32| {
        laid_out(tile.size, decoded(width, height, edge))
            == laid_out(tile.size, decoded(width, height, THUMBNAIL_EDGE))
    };
    (cover..THUMBNAIL_EDGE)
        .find(|&edge| same(still_size, edge) && same(animation_size, edge))
        .unwrap_or(THUMBNAIL_EDGE)
}

/// A picture's size from its header, without decoding it.
fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

impl Media {
    /// The API the viewer downloads through (Save).
    pub fn api(&self) -> &Api {
        &self.api
    }

    pub fn new(api: Api, signals: async_channel::Sender<Signal>) -> Self {
        Self {
            api,
            signals,
            entries: RefCell::default(),
            uses: Cell::new(0),
            waiters: RefCell::default(),
            fresh: RefCell::default(),
            fresh_order: RefCell::default(),
            refresher: RefCell::default(),
            retried: RefCell::default(),
            waiting: RefCell::default(),
            in_flight: Cell::new(0),
            generation: Cell::new(0),
            files: RefCell::default(),
            open_after_refresh: RefCell::default(),
            revealed: RefCell::default(),
            revealed_order: RefCell::default(),
        }
    }

    pub fn clear(&self) {
        self.generation.set(self.generation.get() + 1);
        // Fetches still running keep the old one.
        self.files.replace(AnimationFiles::default());
        self.entries.borrow_mut().clear();
        self.waiters.borrow_mut().clear();
        self.fresh.borrow_mut().clear();
        self.fresh_order.borrow_mut().clear();
        *self.refresher.borrow_mut() = Refresher::default();
        self.retried.borrow_mut().clear();
        self.waiting.borrow_mut().clear();
        self.in_flight.set(0);
        self.open_after_refresh.replace(None);
        self.revealed.borrow_mut().clear();
        self.revealed_order.borrow_mut().clear();
    }

    /// Updates spoiler reveal state for `(scope, id)`, bounding stored scopes.
    pub fn set_revealed(&self, scope: String, id: String, revealed: bool) {
        let mut scopes = self.revealed.borrow_mut();
        let mut order = self.revealed_order.borrow_mut();
        if revealed {
            if !scopes.contains_key(&scope) {
                order.push_back(scope.clone());
            }
            scopes.entry(scope).or_default().insert(id);
            while scopes.len() > MAX_REVEALED {
                let Some(oldest) = order.pop_front() else {
                    break;
                };
                scopes.remove(&oldest);
            }
        } else if let Some(ids) = scopes.get_mut(&scope) {
            ids.remove(&id);
            if ids.is_empty() {
                scopes.remove(&scope);
                order.retain(|existing| existing != &scope);
            }
        }
    }

    /// The attachment with the longest-lived URLs known.
    /// The refreshed URLs, by attachment id.
    pub fn fresh(&self) -> std::cell::Ref<'_, BTreeMap<String, FreshUrl>> {
        self.fresh.borrow()
    }

    pub fn resolve(&self, attachment: &Attachment) -> Attachment {
        caper_client::attachments::resolve(attachment, self.fresh.borrow().get(&attachment.id))
    }

    /// Fills a message tile `size` DIPs large, decoded no larger than it shows
    /// at `picture`'s scale: GTK guesses one until the tile is in a window,
    /// so it loads again when that or another monitor's differs. The viewer
    /// binds the unsized key instead.
    pub fn bind_tile(
        self: &Rc<Self>,
        picture: &gtk::Picture,
        key: &str,
        url: &str,
        size: (i32, i32),
    ) {
        let size = [size.0, size.1].map(|side| side.max(1) as u32);
        let at = move |picture: &gtk::Picture, key: &str| {
            let scale = picture.scale_factor().max(1) as u32;
            tile_key(key, Tile { size, scale })
        };
        let bound = RefCell::new(at(picture, key));
        self.bind(picture, &bound.borrow(), url);
        let (media, key, url) = (Rc::downgrade(self), key.to_owned(), url.to_owned());
        picture.connect_scale_factor_notify(move |picture| {
            let next = at(picture, &key);
            // A tile taken out of its row (recycled) keeps what it has.
            let Some(media) = media.upgrade().filter(|_| picture.root().is_some()) else {
                return;
            };
            let previous = bound.replace(next.clone());
            if previous == next {
                return;
            }
            // The copy for the old scale must not replace the new one.
            if let Some(list) = media.waiters.borrow_mut().get_mut(&previous) {
                list.retain(|weak| weak.upgrade().as_ref() != Some(picture));
            }
            media.bind(picture, &next, &url);
        });
    }

    /// Fills `picture` with the picture for `key` from `url` now or once it
    /// loads. A full-size viewer picture uses [`Self::full_key`].
    pub fn bind(&self, picture: &gtk::Picture, key: &str, url: &str) {
        if let Some(frames) = self.frames(key, url) {
            show(picture, &frames);
            return;
        }
        let mut waiters = self.waiters.borrow_mut();
        let list = waiters.entry(key.to_owned()).or_default();
        list.retain(|weak| {
            weak.upgrade()
                .is_some_and(|picture| picture.parent().is_some())
        });
        list.push(picture.downgrade());
    }

    pub fn full_key(id: &str) -> String {
        format!("{FULL_KEY}{id}")
    }

    /// First frame for a clipboard request: pending, ready, or terminal failure.
    /// Keep polling with the resolved URL so a signed-URL refresh can finish.
    pub fn first_frame(&self, key: &str, url: &str) -> Result<Option<gdk::Texture>, ()> {
        if let Some(frames) = self.frames(key, url) {
            return Ok(frames.first().map(|(texture, _)| texture.clone()));
        }
        if matches!(
            self.entries.borrow().get(key),
            Some(Entry::Failed {
                awaiting_refresh: false,
                ..
            })
        ) {
            Err(())
        } else {
            Ok(None)
        }
    }

    /// An explicit user retry may fetch a failed URL again. Leave pending
    /// refreshes and successful cached images alone.
    pub fn retry(&self, key: &str) {
        let mut entries = self.entries.borrow_mut();
        if matches!(
            entries.get(key),
            Some(Entry::Failed {
                awaiting_refresh: false,
                ..
            })
        ) {
            entries.remove(key);
            self.retried.borrow_mut().remove(key);
        }
    }

    /// The loaded frames for `key`, starting its load when needed.
    fn frames(&self, key: &str, url: &str) -> Option<Rc<Frames>> {
        // A tile shows its key's copy when one is here (your upload's own,
        // or the viewer's) rather than downloading again; the viewer never
        // shows a tile's smaller one.
        if let Some((_, shown)) = tile(key)
            && !self.entries.borrow().contains_key(key)
            && matches!(self.entries.borrow().get(shown), Some(Entry::Ready { .. }))
        {
            return self.frames(shown, url);
        }
        match self.entries.borrow_mut().get_mut(key) {
            Some(Entry::Ready { frames, used }) => {
                *used = self.next_use();
                return Some(frames.clone());
            }
            Some(Entry::Loading) => return None,
            Some(Entry::Failed {
                url: failed,
                awaiting_refresh,
            }) if *awaiting_refresh || failed == url || unsigned(key) => return None,
            _ => {}
        }
        if !unsigned(key) && needs_refresh(url, chrono::Utc::now().timestamp()) {
            let mut entries = self.entries.borrow_mut();
            let refreshing = entries.iter().any(|(other, entry)| {
                refresh_id(other) == refresh_id(key)
                    && matches!(
                        entry,
                        Entry::Failed {
                            awaiting_refresh: true,
                            ..
                        }
                    )
            });
            entries.insert(
                key.to_owned(),
                Entry::Failed {
                    url: url.to_owned(),
                    awaiting_refresh: true,
                },
            );
            drop(entries);
            // Each key retains its terminal failure until a user retry or a
            // newer URL. A new attempt must not wait out the refresher backoff.
            // Tile and original requests can share an outstanding refresh.
            if !refreshing {
                self.want_refresh(refresh_id(key), true);
            }
            return None;
        }
        self.entries
            .borrow_mut()
            .insert(key.to_owned(), Entry::Loading);
        self.waiting
            .borrow_mut()
            .push_back((key.to_owned(), url.to_owned()));
        self.pump();
        None
    }

    fn want_refresh(&self, id: &str, force: bool) {
        let mut refresher = self.refresher.borrow_mut();
        if force {
            refresher.force(id);
        } else {
            refresher.want(id, Instant::now());
        }
        if !refresher.is_empty() {
            let _ = self.signals.try_send(Signal::RefreshMedia);
        }
    }

    /// Your own upload's local copy, so its message needs no download.
    pub fn insert_local(&self, key: &str, image: &Rgba) {
        if matches!(self.entries.borrow().get(key), Some(Entry::Ready { .. })) {
            return;
        }
        if let Some(texture) = texture(image) {
            let frames = self.ready(key, vec![(texture, Duration::ZERO)]);
            self.wake(key, &frames);
        }
    }

    fn next_use(&self) -> u64 {
        self.uses.set(self.uses.get() + 1);
        self.uses.get()
    }

    /// Keeps `frames` for `key`, then releases the least recently used
    /// pictures nothing shows past [`KEPT_BYTES`].
    fn ready(&self, key: &str, frames: Frames) -> Rc<Frames> {
        let frames = Rc::new(frames);
        let used = self.next_use();
        let mut entries = self.entries.borrow_mut();
        entries.insert(
            key.to_owned(),
            Entry::Ready {
                frames: frames.clone(),
                used,
            },
        );
        // A picture holds the textures it shows; an animation also holds
        // its frames (as `frames` here does for the new entry).
        let mut idle: Vec<(u64, usize, String)> = entries
            .iter()
            .filter_map(|(key, entry)| match entry {
                Entry::Ready { frames, used }
                    if Rc::strong_count(frames) == 1
                        && frames.iter().all(|(texture, _)| texture.ref_count() == 1) =>
                {
                    let bytes = frames
                        .iter()
                        .map(|(texture, _)| {
                            texture.width() as usize * texture.height() as usize * 4
                        })
                        .sum();
                    Some((*used, bytes, key.clone()))
                }
                _ => None,
            })
            .collect();
        let mut kept: usize = idle.iter().map(|(_, bytes, _)| bytes).sum();
        idle.sort_unstable();
        for (_, bytes, key) in idle {
            if kept <= KEPT_BYTES {
                break;
            }
            entries.remove(&key);
            kept -= bytes;
        }
        frames
    }

    /// Drops one cached key (such as a full-res viewer image after closing).
    /// Any live `gtk::Picture` still holds its own texture reference.
    pub fn release(&self, key: &str) {
        let mut entries = self.entries.borrow_mut();
        if matches!(entries.get(key), Some(Entry::Ready { .. })) {
            entries.remove(key);
        }
    }

    /// Releases cached decoded media no widget currently displays and drops
    /// raw animation files (already cached on disk) when minimized or idle.
    pub fn trim_idle(&self) {
        let mut entries = self.entries.borrow_mut();
        entries.retain(|_, entry| match entry {
            Entry::Ready { frames, .. } => {
                Rc::strong_count(frames) > 1
                    || frames.iter().any(|(texture, _)| texture.ref_count() > 1)
            }
            _ => true,
        });
        drop(entries);
        self.files.borrow().clear();
    }

    fn wake(&self, key: &str, frames: &Rc<Frames>) {
        let waiters = self.waiters.borrow_mut().remove(key).unwrap_or_default();
        for picture in waiters.iter().filter_map(glib::WeakRef::upgrade) {
            if picture.parent().is_some() {
                show(&picture, frames);
            }
        }
    }

    fn pump(&self) {
        while self.in_flight.get() < MAX_FETCHES {
            let Some((key, url)) = self.waiting.borrow_mut().pop_front() else {
                return;
            };
            self.in_flight.set(self.in_flight.get() + 1);
            let (api, signals, generation) = (
                self.api.clone(),
                self.signals.clone(),
                self.generation.get(),
            );
            let cairo_format = gtk::check_version(4, 14, 0).is_none();
            let (files, file) = (self.files.borrow().clone(), refresh_id(&key).to_owned());
            std::thread::spawn(move || {
                use caper_client::attachments::{decode_animation_at, decode_image};
                let full = key.starts_with(FULL_KEY);
                let result = files.fetch(&api, &file, &url).and_then(|bytes| {
                    let mut decoded = if full {
                        decode_image(&bytes, FULL_EDGE).map(|image| vec![(image, Duration::ZERO)])
                    } else {
                        let edge = tile(&key)
                            .map_or(caper_client::attachments::THUMBNAIL_EDGE, |(tile, _)| {
                                tile_edge(dimensions(&bytes), tile)
                            });
                        decode_animation_at(&bytes, edge, ANIMATION_BYTES).or_else(|| {
                            decode_image(&bytes, edge).map(|image| vec![(image, Duration::ZERO)])
                        })
                    }
                    .ok_or(None)?;
                    // An animation's file is kept for its next decode.
                    if decoded.len() > 1 {
                        files.keep(&file, bytes);
                    }
                    if cairo_format {
                        for (image, _) in &mut decoded {
                            for pixel in image.pixels.as_chunks_mut::<4>().0 {
                                pixel.swap(0, 2);
                                let alpha = u16::from(pixel[3]);
                                if alpha < 255 {
                                    for channel in &mut pixel[..3] {
                                        *channel =
                                            ((u16::from(*channel) * alpha + 127) / 255) as u8;
                                    }
                                }
                            }
                        }
                    }
                    Ok(decoded)
                });
                let _ = signals.try_send(Signal::Media {
                    generation,
                    key,
                    url,
                    premultiplied_bgra: cairo_format,
                    result,
                });
            });
        }
    }

    /// A fetch finished: fill the pictures waiting for it, or remember the
    /// failure (asking for a fresh URL once after a 403/404).
    pub fn loaded(
        &self,
        generation: u64,
        key: String,
        url: String,
        premultiplied_bgra: bool,
        result: Result<Vec<(Rgba, Duration)>, Option<u16>>,
    ) {
        if generation != self.generation.get() {
            return;
        }
        self.in_flight.set(self.in_flight.get().saturating_sub(1));
        let (frames, status): (Option<Frames>, Option<u16>) = match result {
            Ok(raw_frames) => (
                raw_frames
                    .into_iter()
                    .map(|(image, delay)| {
                        texture_owned(image, premultiplied_bgra).map(|texture| (texture, delay))
                    })
                    .collect(),
                None,
            ),
            Err(status) => (None, status),
        };
        match frames {
            Some(frames) if !frames.is_empty() => {
                let frames = self.ready(&key, frames);
                self.wake(&key, &frames);
            }
            _ => {
                let retried = self.retried.borrow().contains(&key);
                let refresh = !unsigned(&key)
                    && on_fetch_failure(status, retried) == FailureAction::RefreshThenRetry;
                if refresh {
                    self.retried.borrow_mut().insert(key.clone());
                }
                let mut entries = self.entries.borrow_mut();
                let failed_count = entries
                    .values()
                    .filter(|entry| matches!(entry, Entry::Failed { .. }))
                    .count();
                if failed_count >= 256 {
                    entries.retain(|_, entry| !matches!(entry, Entry::Failed { .. }));
                    self.retried.borrow_mut().clear();
                }
                entries.insert(
                    key.clone(),
                    Entry::Failed {
                        url,
                        awaiting_refresh: refresh,
                    },
                );
                drop(entries);
                if refresh {
                    self.want_refresh(refresh_id(&key), true);
                } else {
                    self.waiters.borrow_mut().remove(&key);
                }
            }
        }
        self.pump();
    }

    /// Ids whose URLs should be refreshed now (at most the API's batch).
    pub fn take_refresh(&self) -> Vec<String> {
        self.refresher.borrow_mut().take(Instant::now())
    }

    /// Refreshed URLs arrived: keep them, let failed loads try again, and
    /// return a file waiting to open.
    pub fn refreshed(
        &self,
        requested: &[String],
        urls: BTreeMap<String, FreshUrl>,
    ) -> Option<String> {
        {
            let mut fresh = self.fresh.borrow_mut();
            let mut order = self.fresh_order.borrow_mut();
            for (id, url) in &urls {
                if requested.contains(id) {
                    if !fresh.contains_key(id) {
                        order.push_back(id.clone());
                    }
                    fresh.insert(id.clone(), url.clone());
                }
            }
            while fresh.len() > MAX_FRESH {
                let Some(oldest) = order.pop_front() else {
                    fresh.pop_first();
                    continue;
                };
                fresh.remove(&oldest);
            }
        }
        {
            let mut waiters = self.waiters.borrow_mut();
            waiters.retain(|_, list| {
                list.retain(|weak| {
                    weak.upgrade()
                        .is_some_and(|picture| picture.parent().is_some())
                });
                !list.is_empty()
            });
        }
        // Each requested id's keys: its tiles, the viewer's and the full size.
        self.entries.borrow_mut().retain(|key, entry| {
            let id = refresh_id(key);
            let Entry::Failed {
                url,
                awaiting_refresh,
            } = entry
            else {
                return true;
            };
            if !*awaiting_refresh || !requested.iter().any(|requested| requested == id) {
                return true;
            }
            *awaiting_refresh = false;
            // Missing/failed refreshes are terminal. An expired
            // source stays failed until the caller supplies a newer
            // resolved URL; removing it would queue refresh forever.
            // A 403 on an unexpired URL may retry it once on success.
            !(urls
                .get(id)
                .is_some_and(|fresh| fresh.url.is_some() || fresh.preview_url.is_some())
                && !needs_refresh(url, chrono::Utc::now().timestamp()))
        });
        let (id, fallback) = self
            .open_after_refresh
            .borrow_mut()
            .take_if(|(id, _)| requested.contains(id))?;
        Some(
            self.fresh
                .borrow()
                .get(&id)
                .and_then(|fresh| fresh.url.clone())
                .unwrap_or(fallback),
        )
    }

    /// The full file in the browser or the system's player, refreshing first
    /// when its signed URL is about to expire.
    pub fn open(&self, attachment: &Attachment) {
        let attachment = self.resolve(attachment);
        let Some(url) = attachment.url.clone() else {
            return;
        };
        if needs_refresh(&url, chrono::Utc::now().timestamp()) {
            self.open_after_refresh
                .replace(Some((attachment.id.clone(), url)));
            self.want_refresh(&attachment.id, true);
        } else {
            open_uri(&url);
        }
    }
}

/// Opens an http(s) link in the default browser; Caper message links open in Caper.
pub fn open_uri(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    // A Caper message link opens in Caper: it goes to the open window
    // through the same handoff as an OS click (`app::poll_invite_links`),
    // off the UI thread, and to the browser only when nothing took it.
    if let Some(code) =
        caper_client::message_links::parse(url).and_then(|_| caper_client::app_link::link_code(url))
    {
        let url = url.to_owned();
        std::thread::spawn(move || {
            if !caper_client::app_link::hand_off_at(&crate::app::link_handoff(), &code) {
                gtk::glib::MainContext::default().invoke(move || browse(&url));
            }
        });
        return;
    }
    browse(url);
}

fn browse(url: &str) {
    if let Err(error) =
        gtk::gio::AppInfo::launch_default_for_uri(url, None::<&gtk::gio::AppLaunchContext>)
    {
        eprintln!("Couldn’t open a link: {error}");
    }
}

pub fn texture(image: &Rgba) -> Option<gdk::Texture> {
    let [width, height] = image.size;
    if width == 0 || height == 0 || image.pixels.len() != width * height * 4 {
        return None;
    }
    Some(crate::images::texture_from(
        width,
        height,
        image.pixels.clone(),
        false,
        false,
    ))
}

/// Builds a `gdk::Texture` by moving `image.pixels` without cloning.
pub fn texture_owned(image: Rgba, premultiplied_bgra: bool) -> Option<gdk::Texture> {
    let [width, height] = image.size;
    if width == 0 || height == 0 || image.pixels.len() != width * height * 4 {
        return None;
    }
    Some(crate::images::texture_from(
        width,
        height,
        image.pixels,
        premultiplied_bgra,
        premultiplied_bgra,
    ))
}

/// Shows `frames` in `picture`: a still, or an animation that plays while
/// the picture is on screen (`crate::animate`) and stays on its first frame
/// when animations are off.
pub fn show(picture: &gtk::Picture, frames: &Rc<Frames>) {
    let Some((first, _)) = frames.first() else {
        return;
    };
    picture.add_css_class("loaded");
    let animate = frames.len() > 1
        && gtk::Settings::default().is_none_or(|settings| settings.is_gtk_enable_animations());
    if !animate {
        crate::animate::stop(picture);
        picture.set_paintable(Some(first));
        return;
    }
    // Each tile starts its animation from the first frame.
    let frame = crate::animate::play(picture, frames, glib::monotonic_time(), |picture, frame| {
        if let Some(picture) = picture.downcast_ref::<gtk::Picture>() {
            picture.set_paintable(Some(frame));
        }
    });
    picture.set_paintable(Some(&frame));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn releases_least_recently_used_pictures_nothing_shows_past_the_budget() {
        let (sender, _) = async_channel::unbounded();
        let media = Media::new(Api::new("http://127.0.0.1:9").unwrap(), sender);
        let url = "http://127.0.0.1:9/image?exp=4102444800";
        // 4 MiB each: the budget keeps `capacity` that nothing shows.
        let capacity = KEPT_BYTES / (1024 * 1024 * 4);
        let insert = |key: usize| {
            let image = Rgba {
                size: [1024, 1024],
                pixels: vec![0; 1024 * 1024 * 4],
            };
            media.insert_local(&key.to_string(), &image);
        };
        let kept = |key: usize| {
            matches!(
                media.entries.borrow().get(&key.to_string()),
                Some(Entry::Ready { .. })
            )
        };
        for key in 0..capacity {
            insert(key);
        }
        // Shown (a picture holds its texture), and recently looked up.
        let shown = media.first_frame("2", url).unwrap().unwrap();
        assert!(media.first_frame("0", url).unwrap().is_some());
        for key in capacity..(capacity + 9) {
            insert(key);
        }
        assert!(kept(0), "looked up after 1, 3…8, so released after them");
        assert!(kept(2), "a shown picture is never released");
        for key in [1, 3, 8] {
            assert!(!kept(key), "{key} was least recently used");
        }
        assert!((9..(capacity + 9)).all(kept));
        drop(shown);
    }

    #[test]
    fn tiles_decode_at_the_size_they_show_and_never_serve_the_viewer() {
        let at = |size, scale| Tile { size, scale };
        // A tile fitted to its picture decodes at its pixels; a cropped
        // gallery slot is covered; never past the 720px inline media always
        // decoded at, which stays the edge when the size is unknown.
        assert_eq!(tile_edge(Some((1600, 1200)), at([360, 270], 1)), 360);
        assert_eq!(tile_edge(Some((1600, 1200)), at([360, 270], 2)), 720);
        assert_eq!(tile_edge(Some((1600, 900)), at([238, 320], 1)), 569);
        assert_eq!(tile_edge(None, at([52, 52], 1)), 720);
        // GTK widens a tile to its texture's shape at its height: a smaller
        // decode's rounding must not change that. 361px would show this
        // panorama a pixel wider than the 720px decode; a thin one by 15.
        for (photo, tile, edge) in [((1000, 333), [360, 120], 362), ((6000, 80), [360, 5], 639)] {
            assert_eq!(tile_edge(Some(photo), at(tile, 1)), edge);
            for size in [still_size, animation_size] {
                assert_eq!(
                    laid_out(tile, size(photo.0, photo.1, edge)),
                    laid_out(tile, size(photo.0, photo.1, 720)),
                );
            }
        }
        assert_eq!(laid_out([360, 120], still_size(1000, 333, 361)), 361);
        assert_eq!(laid_out([360, 5], still_size(6000, 80, 375)), 375);

        let key = tile_key("attachment", at([360, 270], 2));
        assert_eq!(tile(&key), Some((at([360, 270], 2), "attachment")));
        assert_eq!(refresh_id(&key), "attachment");
        let embed = caper_client::embeds::key("https://example.com/a@2x3:4.png");
        assert_eq!(tile(&embed), None);
        assert!(unsigned(&tile_key(&embed, at([36, 27], 1))));

        let (sender, _) = async_channel::unbounded();
        let media = Media::new(Api::new("http://127.0.0.1:9").unwrap(), sender);
        let url = "http://127.0.0.1:9/image?exp=4102444800";
        let image = Rgba {
            size: [4, 3],
            pixels: vec![0; 4 * 3 * 4],
        };
        // Your upload's own copy fills its tiles without a download.
        media.insert_local("upload", &image);
        assert!(
            media
                .first_frame(&tile_key("upload", at([36, 27], 1)), url)
                .unwrap()
                .is_some()
        );
        // The viewer's copy never comes from a smaller tile.
        media.insert_local(&tile_key("shown", at([36, 27], 1)), &image);
        assert!(matches!(media.first_frame("shown", url), Ok(None)));
    }

    #[test]
    fn expired_clipboard_url_reports_refresh_failure_and_allows_immediate_retry() {
        let url = "http://127.0.0.1:9/image?exp=1";
        let (sender, _) = async_channel::unbounded();
        let media = Media::new(Api::new(url).unwrap(), sender);
        for key in ["attachment".to_owned(), Media::full_key("attachment")] {
            assert!(matches!(media.first_frame(&key, url), Ok(None)));
            let ids = media.take_refresh();
            assert_eq!(ids, ["attachment"]);
            media.refreshed(&ids, BTreeMap::new());
            assert!(media.first_frame(&key, url).is_err());
            media.retry(&key);
            assert!(matches!(media.first_frame(&key, url), Ok(None)));
            let ids = media.take_refresh();
            assert_eq!(
                ids,
                ["attachment"],
                "explicit retry must bypass refresh backoff"
            );
            // Returning the same expired URL is not a successful refresh either.
            media.refreshed(
                &ids,
                BTreeMap::from([(
                    "attachment".into(),
                    FreshUrl {
                        url: Some(url.into()),
                        preview_url: None,
                    },
                )]),
            );
            assert!(media.first_frame(&key, url).is_err());
        }
        assert!(matches!(media.first_frame("shared", url), Ok(None)));
        let ids = media.take_refresh();
        assert!(matches!(media.first_frame("full:shared", url), Ok(None)));
        assert!(
            media.take_refresh().is_empty(),
            "join the in-flight refresh"
        );
        media.refreshed(&ids, BTreeMap::new());
        assert!(media.first_frame("shared", url).is_err());
        assert!(media.first_frame("full:shared", url).is_err());
    }

    #[test]
    fn clipboard_load_reports_failure_retries_and_waits_for_url_refresh() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/image?exp=4102444800",
            listener.local_addr().unwrap()
        );
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 3, image::Rgba([180, 80, 30, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let server = std::thread::spawn(move || {
            for (status, body) in [
                (500, b"refused".to_vec()),
                (200, b"invalid image".to_vec()),
                (403, b"expired".to_vec()),
                (200, png.into_inner()),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                for line in BufReader::new(&socket).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                write!(
                    socket,
                    "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                socket.write_all(&body).unwrap();
            }
        });
        let (sender, receiver) = async_channel::unbounded();
        let media = Media::new(Api::new(&url).unwrap(), sender);
        let key = Media::full_key("attachment");
        // A successful proactive refresh lets the new URL proceed to download.
        assert!(matches!(
            media.first_frame(&key, &url.replace("4102444800", "1")),
            Ok(None)
        ));
        assert!(matches!(
            receiver.recv_blocking().unwrap(),
            Signal::RefreshMedia
        ));
        media.refreshed(
            &media.take_refresh(),
            BTreeMap::from([(
                "attachment".into(),
                FreshUrl {
                    url: Some(url.clone()),
                    preview_url: None,
                },
            )]),
        );
        for attempt in 0..4 {
            if attempt > 0 && attempt < 3 {
                media.retry(&key);
            }
            assert!(matches!(media.first_frame(&key, &url), Ok(None)));
            let Signal::Media {
                generation,
                key: loaded_key,
                url: loaded_url,
                premultiplied_bgra,
                result,
            } = receiver.recv_blocking().unwrap()
            else {
                panic!("expected a completed image load");
            };
            media.loaded(
                generation,
                loaded_key,
                loaded_url,
                premultiplied_bgra,
                result,
            );
            match attempt {
                0 | 1 => assert!(media.first_frame(&key, &url).is_err()),
                2 => {
                    // A 403 is not terminal until the refreshed URL has been tried.
                    assert!(matches!(media.first_frame(&key, &url), Ok(None)));
                    assert!(matches!(
                        receiver.recv_blocking().unwrap(),
                        Signal::RefreshMedia
                    ));
                    media.retry(&key);
                    assert!(matches!(media.first_frame(&key, &url), Ok(None)));
                    media.refreshed(
                        &media.take_refresh(),
                        BTreeMap::from([(
                            "attachment".into(),
                            FreshUrl {
                                url: Some(url.clone()),
                                preview_url: None,
                            },
                        )]),
                    );
                }
                _ => {
                    let texture = media.first_frame(&key, &url).unwrap().unwrap();
                    assert_eq!((texture.width(), texture.height()), (2, 3));
                    let mut pixels = [0; 24];
                    texture.download(&mut pixels, 8);
                    assert_eq!(&pixels[..4], &[30, 80, 180, 255]);
                    media.retry(&key);
                    assert_eq!(media.first_frame(&key, &url).unwrap(), Some(texture));
                }
            }
        }
        server.join().unwrap();
    }
}
