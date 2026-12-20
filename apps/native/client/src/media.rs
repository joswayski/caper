//! The attachment image cache shared by the desktop clients, independent of
//! how each draws textures (egui, Direct2D): a fetch queue, signed-URL
//! refresh scheduling, one refresh-and-retry after a 403/404 load, GIF/WebP
//! animation and memory bounds, keyed by attachment id so refreshed URLs
//! reuse textures. Mirrors `apps/web/src/chat/Attachments.tsx`.
//!
//! Desktop stays open for days, far longer than a message file's signed URL
//! lives (1–2 hours: until the next-but-one full hour), so URLs are refreshed
//! through `POST /api/assets/urls` shortly before they expire and after a
//! 403/404 load. Rendered attachments are rechecked on every frame (see
//! [`Media::visible`]); a signed-in window must repaint well inside the
//! refresh margin even while idle.

use crate::Rgba;
use crate::attachments::{
    AnimationFiles, EXTERNAL_KEY, FULL_EDGE, FailureAction, FreshUrl, Refresher,
    decode_animation_at, decode_image, inline_source, needs_refresh, on_fetch_failure, resolve,
};
use crate::model::{Attachment, AttachmentKind, AttachmentStatus};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

// `media_gateway.rs`, shared with the voice spike where the voice module is
// `crate::media`, names its snapshot by that path.
#[doc(hidden)]
pub use crate::voice_media::Snapshot;

const MAX_FETCHES: usize = 4;
const MAX_TEXTURES: usize = 120;
/// Still textures' pixels together stay within this as well: at high display
/// scales cached inline images otherwise hold tens of MB of GPU (Windows) or
/// main (Linux) memory. The least recently drawn give way first.
const STILL_BUDGET: usize = 64 * 1024 * 1024;
/// GIF frames not drawn for this long are released (a tile scrolled out of
/// view and back soon after keeps playing without a new download).
const GIF_IDLE: Duration = Duration::from_secs(10);
/// Retained GIF frame pixels across every tile (each GIF decodes to at most
/// 32 MiB); the least recently drawn give way first.
const GIF_BUDGET: usize = 64 * 1024 * 1024;

/// An inline animation's frames together stay within this.
const ANIMATION_BYTES: usize = 32 * 1024 * 1024;

const BLUR_KEY: &str = "spoiler-cover:";
const FULL_KEY: &str = "full:";
/// A viewer animation's frames together stay within this (a tile's: 32 MiB).
const FULL_ANIMATION_BYTES: usize = 96 * 1024 * 1024;

/// The cache key of an attachment's spoiler cover.
pub fn spoiler_key(id: &str) -> String {
    format!("{BLUR_KEY}{id}")
}

/// The cache key of an attachment's original as the media viewer shows it:
/// up to [`crate::attachments::FULL_EDGE`], apart from its inline tile.
pub fn full_key(id: &str) -> String {
    format!("{FULL_KEY}{id}")
}

/// The attachment id a cache key belongs to.
fn owner(key: &str) -> &str {
    key.strip_prefix(BLUR_KEY)
        .or_else(|| key.strip_prefix(FULL_KEY))
        .unwrap_or(key)
}

/// How a client makes and updates the textures it draws.
pub trait Textures {
    type Texture;
    type Id: Copy + PartialEq + std::fmt::Debug;
    /// When true, `Media` converts decoded RGBA pixels in place to
    /// premultiplied BGRA on the background fetch thread so `create` and
    /// `update` can upload directly without swizzling on the UI thread.
    const PREMULTIPLIED_BGRA: bool = false;
    /// Make a texture for cache key `key` (an attachment id, or a spoiler-cover key);
    /// `None` when the GPU cannot (a lost device), which shows as a failed image.
    fn create(&mut self, key: &str, image: &Rgba) -> Option<Self::Texture>;
    /// Replace a texture's pixels (the next GIF frame); same size as created.
    fn update(&mut self, texture: &mut Self::Texture, image: &Rgba);
    fn id(texture: &Self::Texture) -> Self::Id;
}

/// Converts unmultiplied RGBA pixels in place to premultiplied BGRA.
fn rgba_to_premultiplied_bgra(pixels: &mut [u8]) {
    for p in pixels.as_chunks_mut::<4>().0 {
        let a = p[3];
        if a == 255 {
            p.swap(0, 2);
        } else if a == 0 {
            *p = [0, 0, 0, 0];
        } else {
            let a32 = u32::from(a);
            let r = ((u32::from(p[0]) * a32 + 127) / 255) as u8;
            let g = ((u32::from(p[1]) * a32 + 127) / 255) as u8;
            let b = ((u32::from(p[2]) * a32 + 127) / 255) as u8;
            *p = [b, g, r, a];
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageState<I> {
    Ready(I),
    Loading,
    Failed,
}

type ImageFrames = Vec<(Rgba, Duration)>;

/// The spoiler cover: blur a bounded still on the CPU; never retain
/// animation frames in the cover.
pub fn blur(image: &Rgba) -> Option<Rgba> {
    let width = u32::try_from(image.size[0]).ok().filter(|&w| w > 0)?;
    let height = u32::try_from(image.size[1]).ok().filter(|&h| h > 0)?;
    let rgba = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(
        width,
        height,
        image.pixels.as_slice(),
    )?;
    let small = image::imageops::thumbnail(&rgba, 32, 32);
    Some(Rgba::from_image(image::imageops::blur(&small, 8.0)))
}

struct FetchPool {
    shared: Arc<(std::sync::Mutex<FetchPoolState>, std::sync::Condvar)>,
    prefix: &'static str,
}

struct FetchPoolState {
    queue: VecDeque<Box<dyn FnOnce() + Send>>,
    workers: usize,
    idle: usize,
    next_id: usize,
}

impl FetchPool {
    fn new(prefix: &'static str) -> Self {
        Self {
            shared: Arc::new((
                std::sync::Mutex::new(FetchPoolState {
                    queue: VecDeque::new(),
                    workers: 0,
                    idle: 0,
                    next_id: 0,
                }),
                std::sync::Condvar::new(),
            )),
            prefix,
        }
    }

    fn global() -> &'static Self {
        static POOL: std::sync::OnceLock<FetchPool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| Self::new("caper-media"))
    }

    fn pictures() -> &'static Self {
        static POOL: std::sync::OnceLock<FetchPool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| Self::new("caper-picture"))
    }

    fn submit(&self, job: Box<dyn FnOnce() + Send>) {
        const IDLE_EXIT: Duration = Duration::from_secs(30);
        let (lock, condvar) = &*self.shared;
        let spawn_index = {
            let mut state = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.queue.push_back(job);
            if state.idle > 0 {
                condvar.notify_one();
                None
            } else if state.workers < MAX_FETCHES {
                state.workers += 1;
                let id = state.next_id;
                state.next_id = state.next_id.wrapping_add(1);
                Some(id)
            } else {
                None
            }
        };
        if let Some(index) = spawn_index {
            let shared = self.shared.clone();
            let prefix = self.prefix;
            let spawned = std::thread::Builder::new()
                .name(format!("{prefix}-{index}"))
                .spawn(move || {
                    let (lock, condvar) = &*shared;
                    loop {
                        let job = {
                            let mut state = lock
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            loop {
                                if let Some(job) = state.queue.pop_front() {
                                    break Some(job);
                                }
                                state.idle += 1;
                                let (guard, result) = condvar
                                    .wait_timeout(state, IDLE_EXIT)
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                state = guard;
                                state.idle -= 1;
                                if let Some(job) = state.queue.pop_front() {
                                    break Some(job);
                                }
                                if result.timed_out() {
                                    state.workers -= 1;
                                    break None;
                                }
                            }
                        };
                        match job {
                            Some(job) => job(),
                            None => break,
                        }
                    }
                });
            if spawned.is_err() {
                let mut state = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.workers = state.workers.saturating_sub(1);
            }
        }
    }
}

/// Runs a short picture/avatar/icon/emoji fetch on a shared bounded worker pool
/// (exits idle threads after 30 s) so opening large spaces does not spawn and
/// tear down dozens of OS threads.
pub fn spawn_picture_fetch(job: impl FnOnce() + Send + 'static) {
    FetchPool::pictures().submit(Box::new(job));
}

enum Entry<T> {
    Loading {
        url: String,
        gif: bool,
    },
    Ready {
        texture: T,
        used: u64,
        /// The texture's pixel bytes.
        bytes: usize,
        animation: Option<Animation>,
        /// A GIF/WebP that decoded to a single frame: CPU `Animation` frames
        /// were dropped to save RAM, and `Media::gif` must not evict/refetch it.
        static_gif: bool,
    },
    Failed {
        url: Option<String>,
        awaiting_refresh: bool,
    },
}

struct Fetched {
    generation: u64,
    id: String,
    result: Result<ImageFrames, Option<u16>>,
}

struct Animation {
    frames: ImageFrames,
    duration_nanos: u128,
    started: Instant,
    shown: usize,
    /// When its tile last drew it.
    seen: Instant,
    bytes: usize,
}

impl Animation {
    /// The frame `elapsed` into the loop, and how long until the next one.
    fn frame_at(&self, elapsed: Duration) -> (usize, Duration) {
        let mut time = elapsed.as_nanos() % self.duration_nanos.max(1);
        for (index, (_, delay)) in self.frames.iter().enumerate() {
            let length = delay.as_nanos();
            if time < length {
                return (index, Duration::from_nanos((length - time) as u64));
            }
            time -= length;
        }
        (0, Duration::from_millis(100))
    }
}

/// Per-account attachment display state. Cleared on logout.
pub struct Media<T: Textures> {
    fresh: BTreeMap<String, FreshUrl>,
    refresher: Refresher,
    images: HashMap<String, Entry<T::Texture>>,
    ready_count: usize,
    failed_count: usize,
    animated_count: usize,
    animation_bytes: usize,
    still_bytes: usize,
    /// Ids that already used their one refresh-and-retry after a 403/404.
    retried: BTreeSet<String>,
    /// Keys shown from a locally decoded image, which has no URL to load again.
    local: BTreeSet<String>,
    waiting: VecDeque<(String, String, bool)>,
    in_flight: usize,
    open_after_refresh: Option<(String, String)>,
    sender: Sender<Fetched>,
    receiver: Receiver<Fetched>,
    api: Option<crate::api::Api>,
    wake: Arc<dyn Fn() + Send + Sync>,
    generation: u64,
    frame: u64,
    /// The long side, in pixels, that inline stills and GIF frames decode
    /// to: [`crate::attachments::THUMBNAIL_EDGE`] unless the client sets the
    /// size it draws them at ([`Media::set_inline_edge`]).
    edge: u32,
    /// GIF files by attachment, so one that scrolls back after its frames
    /// were released, or opens in the viewer, needs no download.
    files: AnimationFiles,
    /// Whether an insert or prior budget overrun requires an eviction check.
    evict_dirty: bool,
}

impl<T: Textures> Media<T> {
    fn count_add(&mut self, entry: &Entry<T::Texture>) {
        match entry {
            Entry::Ready {
                animation: Some(animation),
                ..
            } => {
                self.ready_count += 1;
                self.animated_count += 1;
                self.animation_bytes += animation.bytes;
            }
            Entry::Ready {
                bytes,
                animation: None,
                ..
            } => {
                self.ready_count += 1;
                self.still_bytes += *bytes;
            }
            Entry::Failed { .. } => {
                self.failed_count += 1;
            }
            Entry::Loading { .. } => {}
        }
    }

    fn count_sub(&mut self, entry: &Entry<T::Texture>) {
        match entry {
            Entry::Ready {
                animation: Some(animation),
                ..
            } => {
                self.ready_count -= 1;
                self.animated_count -= 1;
                self.animation_bytes -= animation.bytes;
            }
            Entry::Ready {
                bytes,
                animation: None,
                ..
            } => {
                self.ready_count -= 1;
                self.still_bytes -= *bytes;
            }
            Entry::Failed { .. } => {
                self.failed_count -= 1;
            }
            Entry::Loading { .. } => {}
        }
    }

    fn insert_entry(&mut self, key: String, entry: Entry<T::Texture>) {
        self.count_add(&entry);
        if let Some(old) = self.images.insert(key, entry) {
            self.count_sub(&old);
        }
    }

    fn remove_entry(&mut self, key: &str) {
        if let Some(old) = self.images.remove(key) {
            self.count_sub(&old);
        }
    }

    fn recompute_counts(&mut self) {
        self.ready_count = 0;
        self.failed_count = 0;
        self.animated_count = 0;
        self.animation_bytes = 0;
        self.still_bytes = 0;
        for entry in self.images.values() {
            match entry {
                Entry::Ready {
                    animation: Some(animation),
                    ..
                } => {
                    self.ready_count += 1;
                    self.animated_count += 1;
                    self.animation_bytes += animation.bytes;
                }
                Entry::Ready {
                    bytes,
                    animation: None,
                    ..
                } => {
                    self.ready_count += 1;
                    self.still_bytes += *bytes;
                }
                Entry::Failed { .. } => {
                    self.failed_count += 1;
                }
                Entry::Loading { .. } => {}
            }
        }
    }

    /// Inline images and animations decode at most `edge` pixels on their
    /// long side, the largest the client draws them at its current scale.
    /// When it grows (a higher-DPI monitor), images decoded smaller are
    /// forgotten so they load again sharp; viewer originals are unaffected.
    pub fn set_inline_edge(&mut self, edge: u32) {
        let edge = edge.max(1);
        if edge > self.edge {
            self.images.retain(|key, entry| {
                key.starts_with(FULL_KEY)
                    || self.local.contains(key)
                    || !matches!(entry, Entry::Ready { .. })
            });
            self.recompute_counts();
        }
        self.edge = edge;
    }

    /// Releases cached GPU textures and decoded/raw animation bytes while the
    /// window is hidden in the tray. Locally uploaded images stay because they
    /// have no URL to fetch again; remote images reload on demand when shown.
    pub fn release_hidden(&mut self) {
        self.images
            .retain(|key, entry| self.local.contains(key) || !matches!(entry, Entry::Ready { .. }));
        self.files.clear();
        self.recompute_counts();
        self.evict_dirty = false;
    }

    /// `api` is `None` in tests and fixtures, which never fetch. `wake` is
    /// called from fetch threads when a result is ready for [`Media::poll`].
    pub fn new(api: Option<crate::api::Api>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            fresh: BTreeMap::new(),
            refresher: Refresher::default(),
            images: HashMap::new(),
            ready_count: 0,
            failed_count: 0,
            animated_count: 0,
            animation_bytes: 0,
            still_bytes: 0,
            retried: BTreeSet::new(),
            local: BTreeSet::new(),
            waiting: VecDeque::new(),
            in_flight: 0,
            open_after_refresh: None,
            sender,
            receiver,
            api,
            wake,
            generation: 0,
            frame: 0,
            edge: crate::attachments::THUMBNAIL_EDGE,
            files: AnimationFiles::default(),
            evict_dirty: false,
        }
    }

    pub fn clear(&mut self) {
        self.generation += 1;
        self.fresh.clear();
        self.refresher = Refresher::default();
        self.images.clear();
        self.ready_count = 0;
        self.failed_count = 0;
        self.animated_count = 0;
        self.animation_bytes = 0;
        self.still_bytes = 0;
        self.retried.clear();
        self.local.clear();
        self.waiting.clear();
        self.in_flight = 0;
        self.open_after_refresh = None;
        // Fetches still running keep the old one.
        self.files = AnimationFiles::default();
        self.evict_dirty = false;
    }

    pub fn resolve(&self, attachment: &Attachment) -> Attachment {
        resolve(attachment, self.fresh.get(&attachment.id))
    }

    /// Note a rendered attachment; expiring URLs are queued for refresh.
    pub fn visible(&mut self, attachment: &Attachment, unix_now: i64, now: Instant) {
        if !attachment.unavailable
            && [&attachment.url, &attachment.preview_url]
                .into_iter()
                .flatten()
                .any(|url| needs_refresh(url, unix_now))
        {
            self.refresher.want(&attachment.id, now);
        }
    }

    /// Refresh one attachment's URLs as soon as possible (a viewer load failed).
    pub fn refresh_now(&mut self, id: &str) {
        if !id.starts_with(EXTERNAL_KEY) && !self.retried.contains(id) {
            self.retried.insert(id.to_owned());
            self.refresher.force(id);
        }
    }

    /// The client media loads use, for loads outside this cache.
    pub fn api(&self) -> Option<&crate::api::Api> {
        self.api.as_ref()
    }

    pub fn take_refresh(&mut self, now: Instant) -> Vec<String> {
        self.refresher.take(now)
    }

    /// Apply a refresh response. Returns a URL to open if an open waited on it.
    pub fn refreshed(
        &mut self,
        requested: &[String],
        urls: BTreeMap<String, FreshUrl>,
    ) -> Option<String> {
        for (id, fresh) in urls {
            if requested.contains(&id) {
                self.fresh.insert(id, fresh);
            }
        }
        const MAX_FRESH: usize = 512;
        while self.fresh.len() > MAX_FRESH {
            self.fresh.pop_first();
        }
        let (id, fallback) = self
            .open_after_refresh
            .take_if(|(id, _)| requested.contains(id))?;
        Some(
            self.fresh
                .get(&id)
                .and_then(|fresh| fresh.url.clone())
                .unwrap_or(fallback),
        )
    }

    /// The URL to open the full file now in the system browser or player,
    /// or `None` when the signed URL is about to expire and the open waits
    /// for a refresh (then [`Media::refreshed`] returns it).
    pub fn open(&mut self, attachment: &Attachment, unix_now: i64) -> Option<String> {
        let url = attachment.url.clone()?;
        if needs_refresh(&url, unix_now) && self.api.is_some() {
            self.refresher.force(&attachment.id);
            self.open_after_refresh = Some((attachment.id.clone(), url));
            None
        } else {
            Some(url)
        }
    }

    /// Show a locally decoded image for an attachment (own uploads), so the
    /// pending row and the confirmed message need no download.
    pub fn insert_local(&mut self, textures: &mut T, id: &str, image: Rgba) {
        self.local_spoiler(textures, id, &image);
        // A late local thumbnail must not replace an already loading/playing GIF.
        self.insert_original(textures, id, image);
    }

    pub fn local_spoiler(&mut self, textures: &mut T, id: &str, image: &Rgba) -> ImageState<T::Id> {
        let cover_id = spoiler_key(id);
        if !self.images.contains_key(&cover_id)
            && let Some(mut blurred) = blur(image)
        {
            if T::PREMULTIPLIED_BGRA {
                rgba_to_premultiplied_bgra(&mut blurred.pixels);
            }
            if let Some(texture) = textures.create(&cover_id, &blurred) {
                self.insert_entry(
                    cover_id.clone(),
                    Entry::Ready {
                        texture,
                        used: self.frame,
                        bytes: blurred.pixels.len(),
                        animation: None,
                        static_gif: false,
                    },
                );
                self.local.insert(cover_id.clone());
                self.evict_dirty = true;
            }
        }
        self.image_request(&cover_id, None, false)
    }

    fn insert_original(&mut self, textures: &mut T, id: &str, mut image: Rgba) {
        // A late local thumbnail must not replace an already loading/playing GIF.
        if matches!(
            self.images.get(id),
            Some(
                Entry::Loading { gif: true, .. }
                    | Entry::Ready {
                        animation: Some(_),
                        ..
                    }
                    | Entry::Ready {
                        static_gif: true,
                        ..
                    }
            )
        ) {
            return;
        }
        if T::PREMULTIPLIED_BGRA {
            rgba_to_premultiplied_bgra(&mut image.pixels);
        }
        let Some(texture) = textures.create(id, &image) else {
            return;
        };
        self.local.insert(id.to_owned());
        self.insert_entry(
            id.to_owned(),
            Entry::Ready {
                texture,
                used: self.frame,
                bytes: image.pixels.len(),
                animation: None,
                static_gif: false,
            },
        );
        self.evict_dirty = true;
    }

    /// The ready texture for a cache key (an attachment id, or
    /// [`spoiler_key`]), without marking it used or starting a load.
    pub fn texture(&self, key: &str) -> Option<&T::Texture> {
        match self.images.get(key) {
            Some(Entry::Ready { texture, .. }) => Some(texture),
            _ => None,
        }
    }

    /// The image for an attachment id, starting a load from `url` if needed.
    pub fn image(&mut self, id: &str, url: Option<&str>) -> ImageState<T::Id> {
        self.image_request(id, url, false)
    }

    /// A separate static texture, so revealing always uses the untouched original.
    pub fn spoiler(&mut self, attachment: &Attachment) -> ImageState<T::Id> {
        if attachment.unavailable
            || attachment.status == AttachmentStatus::Failed
            || !matches!(
                attachment.kind,
                AttachmentKind::Image | AttachmentKind::Video
            )
        {
            return ImageState::Failed;
        }
        self.image_request(
            &spoiler_key(&attachment.id),
            attachment
                .preview_url
                .as_deref()
                .or_else(|| inline_source(attachment)),
            false,
        )
    }

    /// The media viewer's copy of `attachment`'s original, loading it from
    /// its URL; a GIF or WebP keeps its animation while `animate`. Returns
    /// its state and, while it plays, when its next frame is due. Draw
    /// [`Media::texture`] of [`full_key`].
    pub fn full(
        &mut self,
        textures: &mut T,
        attachment: &Attachment,
        animate: bool,
        now: Instant,
    ) -> (ImageState<T::Id>, Option<Duration>) {
        let key = full_key(&attachment.id);
        let url = attachment.url.as_deref();
        if animate && matches!(attachment.content_type.as_str(), "image/gif" | "image/webp") {
            self.gif(textures, &key, url, true, now)
        } else {
            (self.image_request(&key, url, false), None)
        }
    }

    /// Forgets a cached image, such as a viewer original no longer shown.
    pub fn release(&mut self, key: &str) {
        self.remove_entry(key);
        self.local.remove(key);
        self.waiting.retain(|(id, _, _)| id != key);
    }

    /// Called only for a visible, ready GIF tile. A local first-frame preview
    /// is replaced once by its original, never on signature refresh alone.
    /// Also returns when the next frame is due, so the caller repaints then
    /// rather than continuously (`None` when paused or a single frame).
    pub fn gif(
        &mut self,
        textures: &mut T,
        id: &str,
        url: Option<&str>,
        playing: bool,
        now: Instant,
    ) -> (ImageState<T::Id>, Option<Duration>) {
        if playing
            && matches!(
                self.images.get(id),
                Some(Entry::Ready {
                    animation: None,
                    static_gif: false,
                    ..
                })
            )
        {
            self.remove_entry(id);
        }
        if let Some(Entry::Ready {
            texture,
            used,
            animation,
            static_gif,
            ..
        }) = self.images.get_mut(id)
        {
            if let Some(animation) = animation {
                *used = self.frame;
                animation.seen = now;
                let (index, next) = if playing {
                    animation.frame_at(now.saturating_duration_since(animation.started))
                } else {
                    (0, Duration::MAX)
                };
                if animation.shown != index {
                    textures.update(texture, &animation.frames[index].0);
                    animation.shown = index;
                }
                let next = (playing && animation.frames.len() > 1).then_some(next);
                return (ImageState::Ready(T::id(texture)), next);
            }
            if *static_gif || !playing {
                *used = self.frame;
                return (ImageState::Ready(T::id(texture)), None);
            }
        }
        (self.image_request(id, url, playing), None)
    }

    fn image_request(&mut self, id: &str, url: Option<&str>, gif: bool) -> ImageState<T::Id> {
        match self.images.get_mut(id) {
            Some(Entry::Ready { texture, used, .. }) => {
                *used = self.frame;
                return ImageState::Ready(T::id(texture));
            }
            Some(Entry::Loading { .. }) => return ImageState::Loading,
            // Retry once when the refresh produced a different URL.
            Some(Entry::Failed {
                url: failed,
                awaiting_refresh,
                ..
            }) if !(*awaiting_refresh && url.is_some() && url != failed.as_deref()) => {
                return ImageState::Failed;
            }
            Some(Entry::Failed { .. }) | None => {}
        }
        // Without a URL (pending uploads, unsigned CDN) only a cached or local
        // image can show; nothing is recorded so a later URL still loads.
        let Some(url) = url else {
            return ImageState::Failed;
        };
        self.insert_entry(
            id.to_owned(),
            Entry::Loading {
                url: url.into(),
                gif,
            },
        );
        self.waiting.push_back((id.to_owned(), url.to_owned(), gif));
        ImageState::Loading
    }

    /// Work waiting for the next [`Media::poll`] or refresh request.
    pub fn busy(&self) -> bool {
        !self.waiting.is_empty() || !self.refresher.is_empty()
    }

    /// When a [`Media::poll`] next releases GIF frames that have not been
    /// drawn: `None` while it holds none.
    pub fn next_release(&self) -> Option<Duration> {
        if self.animated_count == 0 {
            return None;
        }
        self.images
            .values()
            .filter_map(|entry| match entry {
                Entry::Ready {
                    animation: Some(animation),
                    ..
                } => Some(animation.seen),
                _ => None,
            })
            .min()
            .map(|seen| GIF_IDLE.saturating_sub(seen.elapsed()))
    }

    /// Apply finished loads, start queued ones, and bound texture memory.
    pub fn poll(&mut self, textures: &mut T, now: Instant) {
        self.frame += 1;
        let results: Vec<_> = self.receiver.try_iter().collect();
        if !results.is_empty() {
            self.evict_dirty = true;
        }
        for fetched in results {
            if fetched.generation != self.generation {
                continue;
            }
            self.in_flight = self.in_flight.saturating_sub(1);
            let Some(Entry::Loading { url, gif }) = self.images.get(&fetched.id) else {
                continue;
            };
            let url = url.clone();
            let gif = *gif;
            match fetched.result {
                Ok(frames) if !frames.is_empty() => {
                    let Some(texture) = textures.create(&fetched.id, &frames[0].0) else {
                        // No texture without the GPU: failed, not fetched again.
                        self.insert_entry(
                            fetched.id,
                            Entry::Failed {
                                url: Some(url),
                                awaiting_refresh: false,
                            },
                        );
                        continue;
                    };
                    let first_bytes = frames[0].0.pixels.len();
                    let (animation, static_gif) = if gif && frames.len() > 1 {
                        let bytes = frames.iter().map(|(image, _)| image.pixels.len()).sum();
                        let duration_nanos = frames.iter().map(|(_, delay)| delay.as_nanos()).sum();
                        (
                            Some(Animation {
                                frames,
                                duration_nanos,
                                started: now,
                                shown: 0,
                                seen: now,
                                bytes,
                            }),
                            false,
                        )
                    } else {
                        (None, gif)
                    };
                    self.insert_entry(
                        fetched.id,
                        Entry::Ready {
                            texture,
                            used: self.frame,
                            bytes: first_bytes,
                            animation,
                            static_gif,
                        },
                    );
                }
                Ok(_) => {
                    self.remove_entry(&fetched.id);
                }
                Err(status) => {
                    let action = on_fetch_failure(status, self.retried.contains(&fetched.id));
                    let retry = action == FailureAction::RefreshThenRetry
                        && !fetched.id.starts_with(EXTERNAL_KEY);
                    if retry {
                        self.retried.insert(fetched.id.clone());
                        self.refresher.force(owner(&fetched.id));
                    }
                    self.insert_entry(
                        fetched.id,
                        Entry::Failed {
                            url: Some(url),
                            awaiting_refresh: retry,
                        },
                    );
                }
            }
        }
        while self.in_flight < MAX_FETCHES
            && let Some((id, url, gif)) = self.waiting.pop_front()
        {
            let Some(api) = self.api.clone() else {
                // Tests and fixtures: leave the entry loading.
                self.in_flight += 1;
                continue;
            };
            self.in_flight += 1;
            let sender = self.sender.clone();
            let wake = self.wake.clone();
            let generation = self.generation;
            let edge = self.edge;
            let files = self.files.clone();
            let premul_bgra = T::PREMULTIPLIED_BGRA;
            FetchPool::global().submit(Box::new(move || {
                // GIF and WebP keep every composited frame and its delay,
                // never the uploaded poster; stills decode for display
                // only, within memory limits.
                let file = owner(&id);
                let result = files.fetch(&api, file, &url).and_then(|bytes| {
                    let mut frames = if id.starts_with(FULL_KEY) {
                        if gif {
                            decode_animation_at(&bytes, FULL_EDGE, FULL_ANIMATION_BYTES)
                        } else {
                            decode_image(&bytes, FULL_EDGE)
                                .map(|image| vec![(image, Duration::ZERO)])
                        }
                    } else if gif {
                        decode_animation_at(&bytes, edge, ANIMATION_BYTES)
                    } else {
                        decode_image(&bytes, edge).and_then(|image| {
                            let image = if id.starts_with(BLUR_KEY) {
                                blur(&image)?
                            } else {
                                image
                            };
                            Some(vec![(image, Duration::ZERO)])
                        })
                    };
                    // An animation's file is kept for its next decode.
                    if frames.as_ref().is_some_and(|frames| frames.len() > 1) {
                        files.keep(file, bytes);
                    }
                    if premul_bgra && let Some(frames) = frames.as_mut() {
                        for (image, _) in frames.iter_mut() {
                            rgba_to_premultiplied_bgra(&mut image.pixels);
                        }
                    }
                    frames.ok_or(None)
                });
                let _ = sender.send(Fetched {
                    generation,
                    id,
                    result,
                });
                wake();
            }));
        }
        const MAX_FRESH: usize = 512;
        while self.fresh.len() > MAX_FRESH {
            self.fresh.pop_first();
        }
        const MAX_RETRIED: usize = 512;
        while self.retried.len() > MAX_RETRIED {
            self.retried.pop_first();
        }
        // GIF frames are much larger than one texture. Release animations
        // whose tiles have been out of view for a while, not just at 200
        // images, then the least recently drawn past the budget.
        if self.animated_count > 0 {
            let before = self.images.len();
            self.images.retain(|_, entry| {
                !matches!(entry,
                    Entry::Ready { animation: Some(animation), .. }
                        if now.saturating_duration_since(animation.seen) >= GIF_IDLE
                )
            });
            if self.images.len() != before {
                self.recompute_counts();
            }
        }
        if !self.evict_dirty {
            return;
        }
        let mut stay_dirty = false;
        if self.animation_bytes > GIF_BUDGET {
            let mut animated: Vec<(Instant, u64, String)> = self
                .images
                .iter()
                .filter_map(|(id, entry)| match entry {
                    Entry::Ready {
                        animation: Some(animation),
                        used,
                        ..
                    } => Some((animation.seen, *used, id.clone())),
                    _ => None,
                })
                .collect();
            animated.sort();
            for (_, used, id) in animated {
                // Tiles drawn last frame stay, so on-screen GIFs never reload.
                if self.animation_bytes <= GIF_BUDGET || used + 1 >= self.frame {
                    break;
                }
                self.remove_entry(&id);
                self.local.remove(&id);
            }
            if self.animation_bytes > GIF_BUDGET {
                stay_dirty = true;
            }
        }
        if self.ready_count > MAX_TEXTURES {
            let mut used: Vec<(u64, String)> = self
                .images
                .iter()
                .filter_map(|(id, entry)| match entry {
                    Entry::Ready { used, .. } => Some((*used, id.clone())),
                    _ => None,
                })
                .collect();
            used.sort();
            let drop_count = self.ready_count - MAX_TEXTURES;
            for (_, id) in used.into_iter().take(drop_count) {
                self.remove_entry(&id);
                self.local.remove(&id);
            }
        }
        if self.still_bytes > STILL_BUDGET {
            let mut stills: Vec<(u64, String)> = self
                .images
                .iter()
                .filter_map(|(id, entry)| match entry {
                    // Local images have no URL to load them again.
                    Entry::Ready {
                        animation: None,
                        used,
                        ..
                    } if !self.local.contains(id) => Some((*used, id.clone())),
                    _ => None,
                })
                .collect();
            stills.sort();
            for (used, id) in stills {
                // Images drawn last frame stay, so on-screen ones never reload.
                if self.still_bytes <= STILL_BUDGET || used + 1 >= self.frame {
                    break;
                }
                self.remove_entry(&id);
            }
            if self.still_bytes > STILL_BUDGET {
                stay_dirty = true;
            }
        }
        // Cap failed/refresh/retried metadata so long sessions don't leak unboundedly.
        const MAX_FAILED: usize = 256;
        if self.failed_count > MAX_FAILED {
            let excess = self.failed_count - MAX_FAILED;
            let drop_ids: Vec<String> = self
                .images
                .iter()
                .filter(|(_, entry)| matches!(entry, Entry::Failed { .. }))
                .map(|(id, _)| id.clone())
                .take(excess)
                .collect();
            for id in drop_ids {
                self.remove_entry(&id);
            }
        }
        self.evict_dirty = stay_dirty;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::{decode_animation, decode_thumbnail};

    /// Textures that keep their pixels and count creates and updates.
    #[derive(Default)]
    struct Counting {
        next: u64,
        creates: Vec<String>,
        updates: usize,
    }

    struct Texture {
        id: u64,
        image: Rgba,
    }

    impl Textures for Counting {
        type Texture = Texture;
        type Id = u64;
        fn create(&mut self, key: &str, image: &Rgba) -> Option<Texture> {
            self.next += 1;
            self.creates.push(key.to_owned());
            Some(Texture {
                id: self.next,
                image: image.clone(),
            })
        }
        fn update(&mut self, texture: &mut Texture, image: &Rgba) {
            assert_eq!(texture.image.size, image.size);
            self.updates += 1;
            texture.image = image.clone();
        }
        fn id(texture: &Texture) -> u64 {
            texture.id
        }
    }

    fn media() -> Media<Counting> {
        Media::new(None, Arc::new(|| {}))
    }

    fn filled(size: [usize; 2], color: [u8; 4]) -> Rgba {
        Rgba {
            size,
            pixels: color.repeat(size[0] * size[1]),
        }
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const WHITE: [u8; 4] = [255; 4];

    fn attachment(url: Option<&str>) -> Attachment {
        Attachment {
            spoiler: false,
            id: "asset1".into(),
            kind: AttachmentKind::Image,
            content_type: "image/png".into(),
            name: "shot.png".into(),
            size: 10,
            width: Some(1200),
            height: Some(600),
            duration_ms: None,
            preview: true,
            url: url.map(str::to_owned),
            preview_url: url.map(|url| url.replace("original", "preview")),
            unavailable: false,
            status: AttachmentStatus::Ready,
            animated: false,
            voice: false,
            waveform: None,
            transcript: None,
            progress: None,
        }
    }

    const NOW: i64 = 1_790_000_000;

    fn signed(expiry: i64) -> String {
        format!("https://cdn.caper.chat/original/asset1?exp={expiry}&sig=abc")
    }

    #[test]
    fn a_larger_inline_edge_reloads_downloads_but_keeps_local_images() {
        let mut textures = Counting::default();
        let mut media = media();
        media.set_inline_edge(400);
        // An own upload's local preview has no URL to load again.
        media.insert_local(&mut textures, "local", filled([4, 4], RED));
        let url = signed(NOW);
        assert_eq!(media.image("remote", Some(&url)), ImageState::Loading);
        media.poll(&mut textures, Instant::now());
        media
            .sender
            .send(Fetched {
                generation: media.generation,
                id: "remote".into(),
                result: Ok(vec![(filled([4, 4], GREEN), Duration::ZERO)]),
            })
            .unwrap();
        media.poll(&mut textures, Instant::now());
        assert!(matches!(
            media.image("remote", Some(&url)),
            ImageState::Ready(_)
        ));
        // Shrinking keeps what is already decoded.
        media.set_inline_edge(300);
        assert!(media.texture("remote").is_some());
        // Growing (a sharper monitor) loads downloads again at the new size.
        media.set_inline_edge(800);
        assert!(media.texture("remote").is_none());
        assert_eq!(media.image("remote", Some(&url)), ImageState::Loading);
        assert!(media.texture("local").is_some());
        assert!(media.texture(&spoiler_key("local")).is_some());
    }

    #[test]
    fn spoiler_covers_are_blurred_static_cached_and_separate_from_originals() {
        let mut textures = Counting::default();
        let mut media = media();
        let mut image = filled([64, 64], RED);
        for y in 0..64 {
            for x in 32..64 {
                image.pixels[(y * 64 + x) * 4..][..4].copy_from_slice(&BLUE);
            }
        }
        let blurred = blur(&image).unwrap();
        assert_eq!(blurred.size, [32, 32]);
        let pixel = &blurred.pixels[(16 * 32 + 15) * 4..][..4];
        assert!(pixel[0] > 0 && pixel[2] > 0);
        media.insert_local(&mut textures, "asset1", image);
        let mut photo = attachment(Some(&signed(NOW)));
        photo.spoiler = true;
        let ImageState::Ready(cover) = media.spoiler(&photo) else {
            panic!("local cover")
        };
        let ImageState::Ready(original) = media.image("asset1", None) else {
            panic!("original")
        };
        assert_ne!(cover, original);
        assert!(matches!(media.spoiler(&photo), ImageState::Ready(id) if id == cover));
        assert_eq!(textures.creates, [spoiler_key("asset1"), "asset1".into()]);
        assert_eq!(
            media.texture(&spoiler_key("asset1")).unwrap().image,
            blurred
        );
        photo.unavailable = true;
        assert!(matches!(media.spoiler(&photo), ImageState::Failed));

        let mut remote = self::media();
        photo.unavailable = false;
        photo.content_type = "image/gif".into();
        assert!(matches!(remote.spoiler(&photo), ImageState::Loading));
        assert_eq!(
            remote.waiting.front().unwrap().1,
            photo.preview_url.unwrap()
        );
        assert!(
            !remote.waiting.front().unwrap().2,
            "hidden GIFs decode only a still"
        );
    }

    #[test]
    fn gif_and_webp_tiles_replace_local_stills_play_loop_and_honor_reduced_motion() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            for (color, delay) in [(RED, 80), (BLUE, 800)] {
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(4, 2, image::Rgba(color)),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(delay, 1),
                    ))
                    .unwrap();
            }
        }
        // Same red (80ms), blue (800ms) frames, independently encoded as lossless WebP.
        // magick -size 4x2 -delay 8 xc:red -delay 80 xc:blue -loop 0 -define webp:lossless=true animation.webp
        for bytes in [
            bytes.as_slice(),
            include_bytes!("../../../../shared/klipy/animation.webp").as_slice(),
        ] {
            let mut textures = Counting::default();
            let mut media = media();
            let url = signed(NOW);
            media.insert_local(&mut textures, "asset1", decode_thumbnail(bytes).unwrap());
            assert!(matches!(
                media.gif(&mut textures, "asset1", Some(&url), true, Instant::now()),
                (ImageState::Loading, None)
            ));
            media.poll(&mut textures, Instant::now());
            media
                .sender
                .send(Fetched {
                    generation: media.generation,
                    id: "asset1".into(),
                    result: Ok(decode_animation(bytes).unwrap()),
                })
                .unwrap();
            media.poll(&mut textures, Instant::now());
            let now = Instant::now();
            let (ImageState::Ready(texture), Some(next)) =
                media.gif(&mut textures, "asset1", Some(&url), true, now)
            else {
                panic!("GIF must load and play")
            };
            assert!(next <= Duration::from_millis(80));
            let assert_color = |media: &Media<Counting>, expected: [u8; 4]| {
                let shown = media.texture("asset1").unwrap();
                assert_eq!(shown.id, texture);
                assert_eq!(shown.image.size, [4, 2]);
                // WebP's compositing rounds by one channel value in the image decoder.
                for (actual, expected) in shown.image.pixels[..4].iter().zip(expected) {
                    assert!(
                        actual.abs_diff(expected) <= 1,
                        "expected {expected}, got {actual}"
                    );
                }
            };
            assert_color(&media, RED);
            // Re-signing and a late local thumbnail cannot restart or freeze the GIF.
            media.insert_local(&mut textures, "asset1", decode_thumbnail(bytes).unwrap());
            media.gif(
                &mut textures,
                "asset1",
                Some(&signed(NOW + 100)),
                true,
                now + Duration::from_millis(200),
            );
            assert_color(&media, BLUE);
            media.gif(
                &mut textures,
                "asset1",
                Some(&url),
                true,
                now + Duration::from_millis(920),
            );
            assert_color(&media, RED);
            media.gif(
                &mut textures,
                "asset1",
                Some(&url),
                true,
                now + Duration::from_millis(1100),
            );
            assert_color(&media, BLUE);
            let (_, next) = media.gif(
                &mut textures,
                "asset1",
                Some(&url),
                false,
                now + Duration::from_millis(1100),
            );
            assert_eq!(next, None, "a paused GIF schedules no repaint");
            assert_color(&media, RED);
            assert_eq!(textures.updates, 4);
        }
    }

    #[test]
    fn gif_tiles_keep_the_whole_animation_when_full_size_frames_exceed_the_budget() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            for index in 0..60 {
                let color = match index {
                    0 => RED,
                    59 => BLUE,
                    _ => GREEN,
                };
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(720, 400, image::Rgba(color)),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(if index == 59 { 800 } else { 100 }, 1),
                    ))
                    .unwrap();
            }
        }
        let frames = decode_animation(&bytes).unwrap();
        assert_eq!(frames.len(), 60, "a normal GIF must not become a still");
        assert!(
            frames
                .iter()
                .map(|(frame, _)| frame.pixels.len())
                .sum::<usize>()
                <= 32 * 1024 * 1024
        );
        let mut textures = Counting::default();
        let mut media = media();
        let url = signed(NOW);
        media.gif(&mut textures, "asset1", Some(&url), true, Instant::now());
        media.poll(&mut textures, Instant::now());
        media
            .sender
            .send(Fetched {
                generation: media.generation,
                id: "asset1".into(),
                result: Ok(frames),
            })
            .unwrap();
        media.poll(&mut textures, Instant::now());
        let now = Instant::now();
        for (elapsed, playing, expected) in [
            (0, true, RED),
            (5910, true, BLUE),
            (6710, true, RED),
            (6810, true, GREEN),
            (6810, false, RED),
        ] {
            let (ImageState::Ready(texture), _) = media.gif(
                &mut textures,
                "asset1",
                Some(&url),
                playing,
                now + Duration::from_millis(elapsed),
            ) else {
                panic!("GIF must load");
            };
            let shown = media.texture("asset1").unwrap();
            assert_eq!(shown.id, texture);
            assert_eq!(shown.image.pixels[..4], expected, "frame at {elapsed}ms");
        }
    }

    #[test]
    fn gif_frames_outlive_a_short_scroll_away() {
        let mut textures = Counting::default();
        let mut media = media();
        let url = signed(NOW);
        let start = Instant::now();
        media.gif(&mut textures, "asset1", Some(&url), true, start);
        media.poll(&mut textures, start);
        let frames = vec![
            (filled([4, 4], RED), Duration::from_millis(100)),
            (filled([4, 4], BLUE), Duration::from_millis(100)),
        ];
        media
            .sender
            .send(Fetched {
                generation: media.generation,
                id: "asset1".into(),
                result: Ok(frames),
            })
            .unwrap();
        media.poll(&mut textures, start);
        assert!(matches!(
            media.gif(&mut textures, "asset1", Some(&url), true, start),
            (ImageState::Ready(_), Some(_))
        ));
        // Out of view for a few frames and seconds: the frames stay.
        for frame in 1..=5 {
            media.poll(&mut textures, start + Duration::from_secs(frame));
        }
        assert!(matches!(
            media.gif(
                &mut textures,
                "asset1",
                Some(&url),
                true,
                start + Duration::from_secs(5)
            ),
            (ImageState::Ready(_), _)
        ));
        assert!(media.waiting.is_empty(), "scrolling back needs no download");
        // Unseen for longer: released.
        media.poll(&mut textures, start + Duration::from_secs(5) + GIF_IDLE);
        assert!(!media.images.contains_key("asset1"));
        assert!(media.texture("asset1").is_none());
    }

    #[test]
    fn stills_past_the_memory_budget_give_way_least_recently_drawn_first() {
        let mut textures = Counting::default();
        let mut media = media();
        media.insert_local(&mut textures, "local", filled([4, 4], RED));
        let url = signed(NOW);
        let mut load = |media: &mut Media<Counting>, id: &str| {
            assert_eq!(media.image(id, Some(&url)), ImageState::Loading);
            media.poll(&mut textures, Instant::now());
            // 25 MiB: two fit under STILL_BUDGET (64 MiB), three are past it together.
            let image = filled([2560, 2560], GREEN);
            media
                .sender
                .send(Fetched {
                    generation: media.generation,
                    id: id.into(),
                    result: Ok(vec![(image, Duration::ZERO)]),
                })
                .unwrap();
            media.poll(&mut textures, Instant::now());
        };
        load(&mut media, "drawn");
        load(&mut media, "undrawn");
        // Loaded first, but drawn again on a later frame.
        media.poll(&mut Counting::default(), Instant::now());
        assert!(matches!(
            media.image("drawn", Some(&url)),
            ImageState::Ready(_)
        ));
        load(&mut media, "new");
        assert!(media.texture("undrawn").is_none());
        assert!(media.texture("drawn").is_some());
        assert!(media.texture("new").is_some());
        assert!(media.texture("local").is_some(), "no URL to load it again");
    }

    fn deliver(media: &Media<Counting>, result: Result<Rgba, Option<u16>>) {
        media
            .sender
            .send(Fetched {
                generation: media.generation,
                id: "asset1".into(),
                result: result.map(|image| vec![(image, Duration::ZERO)]),
            })
            .unwrap();
    }

    #[test]
    fn forbidden_load_refreshes_retries_once_then_gives_up() {
        let mut textures = Counting::default();
        let mut media = media();
        let first = signed(NOW);
        assert!(matches!(
            media.image("asset1", Some(&first)),
            ImageState::Loading
        ));
        media.poll(&mut textures, Instant::now());
        deliver(&media, Err(Some(403)));
        media.poll(&mut textures, Instant::now());
        assert!(matches!(
            media.image("asset1", Some(&first)),
            ImageState::Failed
        ));
        let requested = media.take_refresh(Instant::now());
        assert_eq!(requested, ["asset1"]);
        let fresh = FreshUrl {
            url: Some(signed(NOW + 90_000)),
            preview_url: None,
        };
        media.refreshed(
            &requested,
            BTreeMap::from([("asset1".into(), fresh.clone())]),
        );
        let resolved = media.resolve(&attachment(Some(&first)));
        assert_eq!(resolved.url, fresh.url);
        let fresh_url = fresh.url.unwrap();
        assert!(matches!(
            media.image("asset1", Some(&fresh_url)),
            ImageState::Loading
        ));
        media.poll(&mut textures, Instant::now());
        deliver(&media, Err(Some(404)));
        media.poll(&mut textures, Instant::now());
        assert!(matches!(
            media.image("asset1", Some(&fresh_url)),
            ImageState::Failed
        ));
        assert!(
            media.take_refresh(Instant::now()).is_empty(),
            "only one retry"
        );
    }

    #[test]
    fn viewer_originals_refresh_their_attachment_once_and_stay_apart_from_tiles() {
        let mut textures = Counting::default();
        let mut media = media();
        let first = attachment(Some(&signed(NOW)));
        let send = |media: &Media<Counting>, result: Result<Rgba, Option<u16>>| {
            media
                .sender
                .send(Fetched {
                    generation: media.generation,
                    id: full_key("asset1"),
                    result: result.map(|image| vec![(image, Duration::ZERO)]),
                })
                .unwrap();
        };
        let now = Instant::now();
        assert!(matches!(
            media.full(&mut textures, &first, true, now),
            (ImageState::Loading, None)
        ));
        let (key, url, gif) = media.waiting.front().cloned().unwrap();
        assert_eq!(
            (key.as_str(), url.as_str(), gif),
            ("full:asset1", first.url.as_deref().unwrap(), false)
        );
        media.poll(&mut textures, now);
        send(&media, Err(Some(403)));
        media.poll(&mut textures, now);
        // The refresh names the attachment, not the viewer's cache key.
        let requested = media.take_refresh(now);
        assert_eq!(requested, ["asset1"]);
        let fresh = FreshUrl {
            url: Some(signed(NOW + 90_000)),
            preview_url: None,
        };
        media.refreshed(&requested, BTreeMap::from([("asset1".into(), fresh)]));
        let refreshed = media.resolve(&first);
        assert!(matches!(
            media.full(&mut textures, &refreshed, true, now).0,
            ImageState::Loading
        ));
        media.poll(&mut textures, now);
        send(&media, Ok(filled([3000, 2], WHITE)));
        media.poll(&mut textures, now);
        assert!(matches!(
            media.full(&mut textures, &refreshed, true, now).0,
            ImageState::Ready(_)
        ));
        assert_eq!(
            media.texture(&full_key("asset1")).unwrap().image.size,
            [3000, 2]
        );
        assert!(
            media.texture("asset1").is_none(),
            "the tile loads on its own"
        );
        media.release(&full_key("asset1"));
        assert!(media.texture(&full_key("asset1")).is_none());
        // Opened once more after its link went stale for good: one refresh only.
        assert!(matches!(
            media.full(&mut textures, &refreshed, true, now).0,
            ImageState::Loading
        ));
        media.poll(&mut textures, now);
        send(&media, Err(Some(403)));
        media.poll(&mut textures, now);
        assert!(media.take_refresh(now).is_empty());
        assert!(matches!(
            media.full(&mut textures, &refreshed, true, now).0,
            ImageState::Failed
        ));
    }

    #[test]
    fn viewer_animations_keep_their_frames_up_to_the_full_edge() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            for color in [RED, BLUE] {
                encoder
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(1600, 10, image::Rgba(color)),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(100, 1),
                    ))
                    .unwrap();
            }
        }
        let tile = decode_animation(&bytes).unwrap();
        assert_eq!(tile[0].0.size, [720, 4]);
        let full = decode_animation_at(&bytes, FULL_EDGE, FULL_ANIMATION_BYTES).unwrap();
        assert_eq!(full.len(), 2);
        assert_eq!(full[1].0.size, [1600, 10]);
        // A damaged last frame still plays the frames before it.
        let cut = decode_animation_at(&bytes[..bytes.len() - 40], FULL_EDGE, FULL_ANIMATION_BYTES);
        assert_eq!(cut.map(|frames| frames.len()), Some(1));
    }

    #[test]
    fn profile_pictures_of_every_uploaded_kind_open_in_the_viewer() {
        // The viewer loads every profile picture as an animation, not knowing its type.
        let apng = include_bytes!("../../../../shared/pictures/two-frames.png");
        let frames = decode_animation_at(apng, FULL_EDGE, FULL_ANIMATION_BYTES).unwrap();
        assert_eq!(frames.len(), 2, "an APNG plays");
        assert_eq!(frames[0].0.size, [40, 30]);
        assert_eq!(frames[1].1, Duration::from_millis(120));
        let still = image::RgbaImage::from_pixel(30, 20, image::Rgba(RED));
        for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg] {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(still.clone())
                .to_rgb8()
                .write_to(&mut bytes, format)
                .unwrap();
            let frames = decode_animation_at(bytes.get_ref(), FULL_EDGE, FULL_ANIMATION_BYTES)
                .unwrap_or_else(|| panic!("{format:?} shows"));
            assert_eq!(frames.len(), 1);
            assert_eq!(frames[0].0.size, [30, 20]);
        }
    }

    #[test]
    fn external_media_failures_never_ask_caper_to_re_sign() {
        let mut textures = Counting::default();
        let mut media = media();
        let id = format!("{EXTERNAL_KEY}https://static.klipy.com/a.gif");
        assert!(matches!(
            media.image(&id, Some("https://static.klipy.com/a.gif")),
            ImageState::Loading
        ));
        media.poll(&mut textures, Instant::now());
        media
            .sender
            .send(Fetched {
                generation: media.generation,
                id: id.clone(),
                result: Err(Some(404)),
            })
            .unwrap();
        media.poll(&mut textures, Instant::now());
        assert!(matches!(
            media.image(&id, Some("https://static.klipy.com/a.gif")),
            ImageState::Failed
        ));
        media.refresh_now(&id); // Opening the failed original in the viewer must not sign it either.
        assert!(media.take_refresh(Instant::now()).is_empty());
    }

    #[test]
    fn loaded_images_are_cached_by_id_across_url_changes() {
        let mut textures = Counting::default();
        let mut media = media();
        media.image("asset1", Some(&signed(NOW)));
        media.poll(&mut textures, Instant::now());
        deliver(&media, Ok(filled([2, 2], WHITE)));
        media.poll(&mut textures, Instant::now());
        assert!(matches!(
            media.image("asset1", Some(&signed(NOW + 1))),
            ImageState::Ready(_)
        ));
        assert_eq!(textures.creates, ["asset1"]);
        // Results from before a logout are ignored.
        media.clear();
        assert!(matches!(
            media.image("asset1", Some(&signed(NOW))),
            ImageState::Loading
        ));
    }

    #[test]
    fn expiring_visible_urls_are_queued_and_opens_wait_for_refresh() {
        let mut media = media();
        let now = Instant::now();
        media.visible(&attachment(Some(&signed(NOW + 86_400))), NOW, now);
        assert!(media.take_refresh(now).is_empty());
        media.visible(&attachment(Some(&signed(NOW + 60))), NOW, now);
        assert_eq!(media.take_refresh(now), ["asset1"]);
        // Without an API (tests, fixtures) nothing can refresh: open now.
        assert_eq!(
            media.open(&attachment(Some(&signed(NOW + 60))), NOW),
            Some(signed(NOW + 60))
        );
        // A pending open receives the refreshed URL, or the old one when the
        // server omitted the file.
        media.open_after_refresh = Some(("asset1".into(), signed(NOW + 60)));
        assert_eq!(
            media.refreshed(&["asset1".into()], BTreeMap::new()),
            Some(signed(NOW + 60))
        );
        media.open_after_refresh = Some(("asset1".into(), signed(NOW + 60)));
        let fresh = FreshUrl {
            url: Some(signed(NOW + 90_000)),
            preview_url: None,
        };
        assert_eq!(
            media.refreshed(
                &["asset1".into()],
                BTreeMap::from([("asset1".into(), fresh)])
            ),
            Some(signed(NOW + 90_000))
        );
    }

    #[test]
    fn single_frame_gif_drops_cpu_animation_without_refetching() {
        let mut textures = Counting::default();
        let mut media = media();
        let url = signed(NOW);
        let now = Instant::now();
        assert_eq!(
            media.gif(&mut textures, "still_gif", Some(&url), true, now),
            (ImageState::Loading, None)
        );
        media.poll(&mut textures, now);
        media
            .sender
            .send(Fetched {
                generation: media.generation,
                id: "still_gif".into(),
                result: Ok(vec![(filled([4, 4], RED), Duration::from_millis(100))]),
            })
            .unwrap();
        media.poll(&mut textures, now);
        assert!(matches!(
            media.images.get("still_gif"),
            Some(Entry::Ready {
                animation: None,
                static_gif: true,
                ..
            })
        ));
        let (state, next) = media.gif(&mut textures, "still_gif", Some(&url), true, now);
        assert!(matches!(state, ImageState::Ready(_)));
        assert_eq!(next, None);
        assert_eq!(textures.creates, ["still_gif"]);
    }
}
