//! Avatars as every client draws them: a person's uploaded picture, else
//! their Caper mascot (`caper_client::avatar_images`), else the caller's
//! initials; a space's uploaded icon, else its initial.
//!
//! One cache on the UI thread serves every panel. Mascots are rasterized
//! once with resvg. Pictures are cached by asset id, never by URL (signed
//! URLs re-sign daily); they are fetched and decoded off the UI thread
//! (`caper_client::pictures::decode`, a square of at most 128 px) and arrive
//! through `WM_LIVE`, after which every panel showing avatars redraws. An
//! animated picture keeps its frames and shows the one due now on a shared
//! clock; message rows redraw on the GIF timer (`next_frame`), so it plays
//! while Caper is watched and holds still with reduced motion. Until a picture is ready, or when
//! it fails, callers see the mascot or initials; a failed URL is not tried
//! again until the server signs a new one.
use caper_client::api::Api;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_numerics::Matrix3x2;

/// Mascots are rasterized at this edge, crisp at 64 DIPs on a 2x display.
const MASCOT_EDGE: u32 = 128;
const MAX_FETCHES: usize = 4;

/// What an avatar shows besides its initials.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Avatar {
    pub mascot: Option<u16>,
    /// The uploaded picture's asset id and its signed URL (absent when the
    /// server signs none: only a cached picture shows).
    pub picture: Option<(String, Option<String>)>,
}

impl Avatar {
    pub fn new(avatar_id: Option<i32>, asset: &Option<String>, url: &Option<String>) -> Self {
        Self {
            mascot: caper_client::caper_avatar_index(avatar_id),
            picture: caper_client::pictures::Source::new(asset, url)
                .map(|s| (s.asset.to_owned(), s.url.map(str::to_owned))),
        }
    }

    /// A space's icon: a picture, never a mascot.
    pub fn icon(space: &caper_client::model::Space) -> Self {
        let avatar = Self::new(None, &space.icon_asset, &space.icon_url);
        if let Some((asset, _)) = &avatar.picture {
            CACHE.with_borrow_mut(|c| {
                c.want_glow.insert(asset.clone());
            });
        }
        avatar
    }
}

/// Ready-to-upload premultiplied BGRA frame computed off the UI thread.
#[derive(Clone)]
struct BgraFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    delay: Duration,
}

type GlowColors = Option<[caper_client::space_glow::Rgb; 2]>;
type Loaded = (u64, String, String, Option<(Vec<BgraFrame>, GlowColors)>);

struct Frame {
    bitmap: ID2D1Bitmap1,
    brush: std::cell::OnceCell<ID2D1BitmapBrush1>,
    delay: Duration,
}

/// An uploaded picture on the GPU: its frames, total pixel bytes and how long each shows.
struct Picture {
    frames: Vec<Frame>,
    total: Duration,
    bytes: usize,
}

impl Picture {
    /// The frame due now and how long until the next one; a still has none.
    fn now(&self, motion: bool) -> (&Frame, Option<Duration>) {
        if !motion || self.frames.len() < 2 || self.total.is_zero() {
            return (&self.frames[0], None);
        }
        let total = self.total.as_millis().max(1);
        let mut at = (EPOCH.with(|e| e.elapsed()).as_millis() % total) as u64;
        for frame in &self.frames {
            let d = frame.delay.as_millis() as u64;
            if at < d {
                return (frame, Some(Duration::from_millis(d - at)));
            }
            at -= d;
        }
        (&self.frames[0], Some(Duration::from_millis(10)))
    }
}

const MAX_PICTURES: usize = 512;
const MAX_ANIMATED_PICTURES: usize = 64;
const MAX_ANIMATED_BYTES: usize = 32 * 1024 * 1024;
const MAX_MASCOTS: usize = 128;
const MAX_DECODED: usize = 64;
const MAX_FAILED: usize = 512;

struct Cache {
    api: Option<Api>,
    hwnd: isize,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    mascots: HashMap<u16, Option<ID2D1Bitmap1>>,
    mascot_order: VecDeque<u16>,
    /// Decoded premultiplied BGRA pictures awaiting their bitmaps, then the bitmaps.
    decoded: HashMap<String, Vec<BgraFrame>>,
    pictures: HashMap<String, std::rc::Rc<Picture>>,
    used: HashMap<String, u64>,
    clock: u64,
    /// Bumped on sign-out so in-flight loads from the previous account drop.
    generation: u64,
    loading: HashSet<String>,
    failed: HashMap<String, String>,
    /// Space icon assets whose glow colours should be sampled off the UI thread.
    want_glow: HashSet<String>,
    /// Each loaded space icon's two glow colours (`caper_client::space_glow`),
    /// `None` for one without a clear colour.
    glows: HashMap<String, GlowColors>,
    /// Custom emoji: decoded whole on a transparent square, never cropped.
    whole: HashSet<String>,
    /// Local draft previews with no URL to reload them from.
    local_keys: HashSet<String>,
    /// A custom emoji's picture arrived since `take_emoji_loaded`.
    emoji_loaded: bool,
}

impl Default for Cache {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            api: None,
            hwnd: 0,
            tx,
            rx,
            mascots: HashMap::new(),
            mascot_order: VecDeque::new(),
            decoded: HashMap::new(),
            pictures: HashMap::new(),
            used: HashMap::new(),
            clock: 0,
            generation: 0,
            loading: HashSet::new(),
            failed: HashMap::new(),
            want_glow: HashSet::new(),
            glows: HashMap::new(),
            whole: HashSet::new(),
            local_keys: HashSet::new(),
            emoji_loaded: false,
        }
    }
}

impl Cache {
    fn touch(&mut self, asset: &str) {
        self.clock = self.clock.wrapping_add(1);
        if let Some(slot) = self.used.get_mut(asset) {
            *slot = self.clock;
        } else {
            self.used.insert(asset.to_owned(), self.clock);
        }
    }

    fn trim_decoded(&mut self) {
        while self.decoded.len() > MAX_DECODED {
            let Some(oldest) = self
                .decoded
                .keys()
                .min_by_key(|k| self.used.get(*k).copied().unwrap_or(0))
                .cloned()
            else {
                break;
            };
            self.decoded.remove(&oldest);
            self.used.remove(&oldest);
            if !self.pictures.contains_key(&oldest) {
                self.glows.remove(&oldest);
                self.whole.remove(&oldest);
            }
        }
    }

    fn trim_pictures(&mut self) {
        let mut animated = self
            .pictures
            .values()
            .filter(|p| p.frames.len() > 1)
            .count();
        let mut animated_bytes: usize = self
            .pictures
            .values()
            .filter(|p| p.frames.len() > 1)
            .map(|p| p.bytes)
            .sum();
        while animated > MAX_ANIMATED_PICTURES || animated_bytes > MAX_ANIMATED_BYTES {
            let Some((oldest, bytes)) = self
                .pictures
                .iter()
                .filter(|(_, p)| p.frames.len() > 1)
                .min_by_key(|(k, _)| self.used.get(*k).copied().unwrap_or(0))
                .map(|(k, p)| (k.clone(), p.bytes))
            else {
                break;
            };
            self.pictures.remove(&oldest);
            self.used.remove(&oldest);
            self.glows.remove(&oldest);
            self.whole.remove(&oldest);
            animated -= 1;
            animated_bytes = animated_bytes.saturating_sub(bytes);
        }
        while self.pictures.len() > MAX_PICTURES {
            let Some(oldest) = self
                .pictures
                .keys()
                .min_by_key(|k| self.used.get(*k).copied().unwrap_or(0))
                .cloned()
            else {
                break;
            };
            self.pictures.remove(&oldest);
            self.used.remove(&oldest);
            self.glows.remove(&oldest);
            self.whole.remove(&oldest);
        }
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::default();
    /// Every animated avatar shares one clock, so the same picture plays in step everywhere.
    static EPOCH: Instant = Instant::now();
    /// The soonest next frame of the animated pictures drawn since `take_due`.
    static DUE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// When the soonest next frame of an animated picture drawn since the last
/// call is due, and starts over. Panels other than message rows (the rail,
/// the sidebar's DMs and account bar, the member list) call it around their
/// draw and redraw on the avatar timer, so their pictures play at full speed.
pub fn take_due() -> Option<Duration> {
    DUE.take()
}

/// Pictures load through `api` and wake `hwnd` when they arrive.
pub fn connect(api: Api, hwnd: HWND) {
    CACHE.with_borrow_mut(|c| {
        c.api = Some(api);
        c.hwnd = hwnd.0 as isize;
    });
}

/// Signed out: pictures belong to the account that saw them.
pub fn clear() {
    CACHE.with_borrow_mut(|c| {
        c.generation = c.generation.wrapping_add(1);
        c.loading.clear();
        c.decoded.clear();
        c.pictures.clear();
        c.used.clear();
        c.failed.clear();
        c.want_glow.clear();
        c.glows.clear();
        c.whole.clear();
        c.local_keys.clear();
    });
}

/// A private profile preview, removed when its editor closes or replaces it.
pub fn local(key: String, image: caper_client::Rgba) {
    let frame = BgraFrame {
        width: image.size[0] as u32,
        height: image.size[1] as u32,
        pixels: premultiplied(&image.pixels),
        delay: Duration::ZERO,
    };
    CACHE.with_borrow_mut(|c| {
        c.local_keys.insert(key.clone());
        c.decoded.insert(key, vec![frame]);
    });
}

/// A space icon just uploaded: its decoded `frames` (all of them, so an
/// animated icon plays) and glow colours stand in for `asset` until the
/// cache fetches it like any other picture.
pub fn seed_icon(asset: &str, frames: caper_client::pictures::Frames) {
    let colors = frames.first().and_then(|(image, _)| glow(image));
    let frames: Vec<BgraFrame> = frames
        .into_iter()
        .filter(|(image, _)| image.size[0] > 0 && image.size[1] > 0)
        .map(|(image, delay)| BgraFrame {
            width: image.size[0] as u32,
            height: image.size[1] as u32,
            pixels: premultiplied(&image.pixels),
            delay,
        })
        .collect();
    if frames.is_empty() {
        return;
    }
    CACHE.with_borrow_mut(|c| {
        c.pictures.remove(asset);
        c.failed.remove(asset);
        c.want_glow.insert(asset.to_owned());
        c.glows.insert(asset.to_owned(), colors);
        c.touch(asset);
        c.decoded.insert(asset.to_owned(), frames);
        c.trim_decoded();
    });
}

pub fn forget_local(key: &str) {
    CACHE.with_borrow_mut(|c| {
        c.local_keys.remove(key);
        c.decoded.remove(key);
        c.pictures.remove(key);
    });
}

/// Keep the saved draft visible while its server URL is still loading.
pub fn save_local(key: &str, asset: &str) {
    CACHE.with_borrow_mut(|c| {
        if let Some(image) = c.decoded.get(key).cloned() {
            c.decoded.insert(asset.to_owned(), image);
        }
        if let Some(picture) = c.pictures.get(key).cloned() {
            c.pictures.insert(asset.to_owned(), picture);
        }
    });
}

/// Takes finished loads; true when a picture became ready, so panels that
/// show avatars redraw.
pub fn poll() -> bool {
    CACHE.with_borrow_mut(|c| {
        let mut ready = false;
        while let Ok((generation, asset, url, loaded)) = c.rx.try_recv() {
            if generation != c.generation {
                continue;
            }
            c.loading.remove(&asset);
            match loaded {
                Some((frames, glow_colors)) => {
                    c.emoji_loaded |= c.whole.contains(&asset);
                    c.failed.remove(&asset);
                    c.pictures.remove(&asset);
                    if let Some(colors) = glow_colors {
                        c.glows.insert(asset.clone(), Some(colors));
                    } else if c.want_glow.contains(&asset) {
                        c.glows.insert(asset.clone(), None);
                    }
                    c.touch(&asset);
                    c.decoded.insert(asset, frames);
                    c.trim_decoded();
                    ready = true;
                }
                None => {
                    if c.failed.len() >= MAX_FAILED {
                        c.failed.clear();
                    }
                    c.failed.insert(asset, url);
                }
            }
        }
        ready
    })
}

/// A picture's glow colours, sampled at most 32 px square.
fn glow(image: &caper_client::Rgba) -> Option<[caper_client::space_glow::Rgb; 2]> {
    let [w, h] = image.size;
    if w.max(h) <= 32 {
        return caper_client::space_glow::icon_colors(&image.pixels);
    }
    let full = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(
        w as u32,
        h as u32,
        image.pixels.as_slice(),
    )?;
    caper_client::space_glow::icon_colors(&image::imageops::thumbnail(&full, 32, 32))
}

/// `avatar`'s glow colours: its loaded picture's, else (a monogram, a
/// picture still loading or without a clear colour) Caper green.
pub fn glow_colors(avatar: &Avatar) -> [caper_client::space_glow::Rgb; 2] {
    CACHE.with_borrow(|c| {
        avatar
            .picture
            .as_ref()
            .and_then(|(asset, _)| *c.glows.get(asset)?)
            .unwrap_or(caper_client::space_glow::DEFAULT_COLORS)
    })
}

/// Unmultiplied RGBA to premultiplied BGRA, Direct2D's bitmap format.
fn premultiplied(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for p in rgba.as_chunks::<4>().0 {
        let a = p[3];
        if a == 255 {
            out.extend_from_slice(&[p[2], p[1], p[0], 255]);
        } else if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let a32 = u32::from(a);
            let m = |c: u8| ((u32::from(c) * a32 + 127) / 255) as u8;
            out.extend_from_slice(&[m(p[2]), m(p[1]), m(p[0]), a]);
        }
    }
    out
}

fn svg_bitmap(dc: &ID2D1DeviceContext, svg: &[u8], edge: u32) -> Option<ID2D1Bitmap1> {
    let tree = resvg::usvg::Tree::from_data(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(edge, edge)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(
            edge as f32 / tree.size().width(),
            edge as f32 / tree.size().height(),
        ),
        &mut pixmap.as_mut(),
    );
    // tiny-skia is premultiplied RGBA already: swap to BGRA.
    let mut pixels = pixmap.take();
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    crate::gfx::bitmap_on(dc, edge, edge, &pixels).ok()
}

fn mascot(dc: &ID2D1DeviceContext, index: u16) -> Option<ID2D1Bitmap1> {
    let svg = caper_client::avatar_images::svg(usize::from(index))?;
    svg_bitmap(dc, svg.as_bytes(), MASCOT_EDGE)
}

struct DrawnFrame {
    bitmap: ID2D1Bitmap1,
    brush: Option<ID2D1BitmapBrush1>,
    picture: bool,
    next: Option<Duration>,
}

fn frame(dc: &ID2D1DeviceContext, avatar: &Avatar) -> Option<DrawnFrame> {
    let shown = picture_frame(dc, avatar);
    if let Some(next) = shown.as_ref().and_then(|f| f.next) {
        DUE.set(Some(DUE.get().map_or(next, |d| d.min(next))));
    }
    shown
}

/// The bitmap `avatar` shows now and whether it is an uploaded picture
/// (drawn as a rounded square) rather than a mascot (drawn whole); a
/// picture not loaded yet starts loading. `None`: draw the initials.
pub fn bitmap(dc: &ID2D1DeviceContext, avatar: &Avatar) -> Option<(ID2D1Bitmap1, bool)> {
    frame(dc, avatar).map(|f| (f.bitmap, f.picture))
}

/// When `avatar`'s next frame is due, for an animated picture that is
/// playing; `None` for a still, a mascot or with reduced motion.
pub fn next_frame(dc: &ID2D1DeviceContext, avatar: &Avatar) -> Option<Duration> {
    frame(dc, avatar).and_then(|f| f.next)
}

fn frame_brush(dc: &ID2D1DeviceContext, f: &Frame) -> Option<ID2D1BitmapBrush1> {
    if let Some(brush) = f.brush.get() {
        return Some(brush.clone());
    }
    let brush = unsafe {
        dc.CreateBitmapBrush(
            &f.bitmap,
            Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            }),
            None,
        )
        .ok()?
    };
    let _ = f.brush.set(brush.clone());
    Some(brush)
}

fn picture_frame(dc: &ID2D1DeviceContext, avatar: &Avatar) -> Option<DrawnFrame> {
    CACHE.with_borrow_mut(|c| {
        if let Some((asset, url)) = &avatar.picture {
            let motion = crate::files::motion();
            if let Some(p) = c.pictures.get(asset).cloned() {
                c.touch(asset);
                let (f, next) = p.now(motion);
                let brush = frame_brush(dc, f);
                return Some(DrawnFrame {
                    bitmap: f.bitmap.clone(),
                    brush,
                    picture: true,
                    next,
                });
            }
            if let Some(frames) = c.decoded.remove(asset) {
                let bytes: usize = frames.iter().map(|frame| frame.pixels.len()).sum();
                let bitmaps: Option<Vec<Frame>> = frames
                    .iter()
                    .map(|frame| {
                        crate::gfx::bitmap_on(dc, frame.width, frame.height, &frame.pixels)
                            .ok()
                            .map(|bitmap| Frame {
                                bitmap,
                                brush: std::cell::OnceCell::new(),
                                delay: frame.delay,
                            })
                    })
                    .collect();
                if let Some(frames) = bitmaps.filter(|f| !f.is_empty()) {
                    let total = frames.iter().map(|f| f.delay).sum();
                    let p = std::rc::Rc::new(Picture {
                        frames,
                        total,
                        bytes,
                    });
                    c.pictures.insert(asset.clone(), p.clone());
                    c.touch(asset);
                    c.trim_pictures();
                    let (f, next) = p.now(motion);
                    let brush = frame_brush(dc, f);
                    return Some(DrawnFrame {
                        bitmap: f.bitmap.clone(),
                        brush,
                        picture: true,
                        next,
                    });
                }
            }
            if let Some(url) = url {
                fetch(c, asset, url);
            }
        }
        let index = avatar.mascot?;
        if let Some(existing) = c.mascots.get(&index) {
            return existing.clone().map(|bitmap| DrawnFrame {
                bitmap,
                brush: None,
                picture: false,
                next: None,
            });
        }
        while c.mascots.len() >= MAX_MASCOTS {
            let Some(oldest) = c.mascot_order.pop_front() else {
                break;
            };
            c.mascots.remove(&oldest);
        }
        let created = mascot(dc, index);
        c.mascots.insert(index, created.clone());
        c.mascot_order.push_back(index);
        created.map(|bitmap| DrawnFrame {
            bitmap,
            brush: None,
            picture: false,
            next: None,
        })
    })
}

/// Starts loading `asset` from `url` unless it is on its way, failed at
/// this URL, or the fetches are busy (the next draw asks again).
fn fetch(c: &mut Cache, asset: &str, url: &str) {
    let Some(api) = &c.api else { return };
    if c.loading.contains(asset)
        || c.failed.get(asset).is_some_and(|failed| failed == url)
        || c.loading.len() >= MAX_FETCHES
    {
        return;
    }
    c.loading.insert(asset.to_owned());
    let (api, tx, hwnd, generation) = (api.clone(), c.tx.clone(), c.hwnd, c.generation);
    let whole = c.whole.contains(asset);
    let compute_glow = !whole && c.want_glow.contains(asset);
    let (asset, url) = (asset.to_owned(), url.to_owned());
    caper_client::media::spawn_picture_fetch(move || {
        let loaded = api
            .fetch_media(&url)
            .ok()
            .and_then(|bytes| {
                // Windows shows a custom emoji's first frame, like every picture's.
                if whole {
                    caper_client::pictures::decode_whole(&bytes, false)
                } else {
                    caper_client::pictures::decode(&bytes, true)
                }
            })
            .filter(|f| f.iter().all(|(i, _)| i.size[0] > 0 && i.size[1] > 0))
            .filter(|f| !f.is_empty())
            .map(|frames| {
                let glow_colors = if compute_glow {
                    frames.first().and_then(|(i, _)| glow(i))
                } else {
                    None
                };
                let bgra = frames
                    .into_iter()
                    .map(|(image, delay)| BgraFrame {
                        width: image.size[0] as u32,
                        height: image.size[1] as u32,
                        pixels: premultiplied(&image.pixels),
                        delay,
                    })
                    .collect();
                (bgra, glow_colors)
            });
        let _ = tx.send((generation, asset, url, loaded));
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd as _)),
                crate::live::WM_LIVE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

/// Whether a custom emoji's picture is ready to draw; starts loading it
/// otherwise. Until it is (and when it fails) callers show its `:name:`.
pub fn emoji_ready(emoji: &caper_client::custom_emoji::CustomEmoji) -> bool {
    let Some(source) = emoji.source() else {
        return false;
    };
    CACHE.with_borrow_mut(|c| {
        if !c.whole.contains(source.asset) {
            c.whole.insert(source.asset.to_owned());
        }
        if c.pictures.contains_key(source.asset) || c.decoded.contains_key(source.asset) {
            return true;
        }
        if let Some(url) = source.url {
            fetch(c, source.asset, url);
        }
        false
    })
}

/// True once after a custom emoji's picture arrived: rows that show one
/// lay out again, swapping its `:name:` for the picture.
pub fn take_emoji_loaded() -> bool {
    CACHE.with_borrow_mut(|c| std::mem::take(&mut c.emoji_loaded))
}

/// Draws a custom emoji whole in the square `r` (DIPs): transparent
/// around it, no rounded corners. False when its picture isn't ready.
pub fn draw_emoji(
    dc: &ID2D1DeviceContext,
    emoji: &caper_client::custom_emoji::CustomEmoji,
    r: D2D_RECT_F,
) -> bool {
    if !emoji_ready(emoji) {
        return false;
    }
    let avatar = Avatar {
        mascot: None,
        picture: Some((emoji.emoji_asset.clone(), emoji.emoji_url.clone())),
    };
    let Some((bitmap, _)) = bitmap(dc, &avatar) else {
        return false;
    };
    unsafe {
        dc.DrawBitmap(
            &bitmap,
            Some(&r),
            1.0,
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            None,
            None,
        );
    }
    true
}

/// Draws the local picture `key` (`local`) whole in `r`, as `draw_emoji`
/// does: Add emoji's previews. False when it isn't there.
pub fn draw_local(dc: &ID2D1DeviceContext, key: &str, r: D2D_RECT_F) -> bool {
    let avatar = Avatar {
        mascot: None,
        picture: Some((key.to_owned(), None)),
    };
    let Some((bitmap, _)) = bitmap(dc, &avatar) else {
        return false;
    };
    unsafe {
        dc.DrawBitmap(
            &bitmap,
            Some(&r),
            1.0,
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            None,
            None,
        );
    }
    true
}

/// Draws a remote thumbnail (`key`, `url`) into rounded rect `r`.
/// Photos/videos (`whole == false`) center-crop edge-to-edge with no letterbox
/// bars; custom emojis (`whole == true`) preserve transparency/whole silhouette.
/// Starts loading it in the background on first draw; returns true once drawn.
pub fn draw_thumbnail(
    dc: &ID2D1DeviceContext,
    key: &str,
    url: &str,
    r: D2D_RECT_F,
    radius: f32,
    whole: bool,
) -> bool {
    if whole {
        CACHE.with_borrow_mut(|c| {
            c.whole.insert(key.to_owned());
        });
    }
    let avatar = Avatar {
        mascot: None,
        picture: Some((key.to_owned(), Some(url.to_owned()))),
    };
    let Some((bmp, true)) = bitmap(dc, &avatar) else {
        return false;
    };
    crate::files::cover(dc, &bmp, r, radius).is_ok()
}

/// Draws `avatar` in `r` (DIPs): a picture clipped to a rounded square of
/// `radius`, or the mascot whole. False when neither is ready, so the
/// caller draws its initials.
pub fn draw(dc: &ID2D1DeviceContext, avatar: &Avatar, r: D2D_RECT_F, radius: f32) -> bool {
    let Some(DrawnFrame {
        bitmap,
        brush,
        picture,
        ..
    }) = frame(dc, avatar)
    else {
        return false;
    };
    unsafe {
        let size = bitmap.GetPixelSize();
        if size.width == 0 || size.height == 0 {
            return false;
        }
        if !picture {
            dc.DrawBitmap(
                &bitmap,
                Some(&r),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
            return true;
        }
        let Some(brush) = brush else {
            return false;
        };
        let (sx, sy) = (
            (r.right - r.left) / size.width as f32,
            (r.bottom - r.top) / size.height as f32,
        );
        brush.SetTransform(&Matrix3x2 {
            M11: sx,
            M12: 0.0,
            M21: 0.0,
            M22: sy,
            M31: r.left,
            M32: r.top,
        });
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            },
            &brush,
        );
    }
    true
}

/// Every person shape the server sends carries the same picture fields.
pub trait Face {
    fn avatar(&self) -> Avatar;
}

macro_rules! face {
    ($($kind:ty),* $(,)?) => {$(
        impl Face for $kind {
            fn avatar(&self) -> Avatar {
                Avatar::new(self.avatar_id, &self.avatar_asset, &self.avatar_url)
            }
        }
    )*};
}

face!(
    caper_client::model::Account,
    caper_client::model::Inviter,
    caper_client::model::DirectPeer,
    caper_client::model::BlockedAccount,
    caper_client::model::VoiceOccupant,
    caper_client::model::Member,
    caper_client::model::Person,
    caper_client::model::Author,
    caper_client::model::Reactor,
);

/// A round avatar centred on (`cx`, `cy`) with radius `r`: the picture or
/// mascot, else `initials` on a circle of `color`.
pub fn circle(
    g: &crate::gfx::Gfx,
    dc: &ID2D1DeviceContext,
    avatar: &Avatar,
    (cx, cy, r): (f32, f32, f32),
    color: u32,
    initials: &str,
) -> windows::core::Result<()> {
    let bounds = crate::gfx::rect(cx - r, cy - r, cx + r, cy + r);
    if draw(dc, avatar, bounds, r * 2.0 * 0.3) {
        return Ok(());
    }
    unsafe {
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: windows_numerics::Vector2 { X: cx, Y: cy },
                radiusX: r,
                radiusY: r,
            },
            &g.solid(color)?,
        );
    }
    if initials.is_empty() {
        return Ok(());
    }
    let i = g.layout(&crate::gfx::wide(initials), &g.formats.direct_initials, 1e6)?;
    crate::emoji::apply(&i, initials, 8.5, 1.0)?;
    let m = crate::gfx::metrics(&i);
    crate::text::draw(
        dc,
        &i,
        cx - m.widthIncludingTrailingWhitespace / 2.0,
        cy - m.height / 2.0,
        &g.brushes.text,
    );
    Ok(())
}

/// Drops cached avatar/mascot GPU bitmaps and decoded frames while hidden in
/// the tray (keeping local draft previews and sampled glow colours intact).
pub fn release_hidden() {
    CACHE.with_borrow_mut(|c| {
        let local = &c.local_keys;
        c.pictures.retain(|k, _| local.contains(k));
        c.decoded.retain(|k, _| local.contains(k));
        c.mascots.clear();
        c.mascot_order.clear();
        c.used.retain(|k, _| local.contains(k));
    });
}

impl crate::App {
    /// A custom emoji's picture arrived: realized rows with custom reactions
    /// lay out again, so their `:name:` gives way to the picture.
    pub fn emoji_pictures_loaded(&mut self) {
        let custom = |m: &crate::model::Message| m.reactions.iter().any(|r| r.custom.is_some());
        for i in self.rows.lo..self.c.messages.len() {
            if self.rows.row(i).is_some()
                && custom(&self.c.messages[i])
                && let Err(e) = self.rows.replace(&self.g, &self.c, i)
            {
                eprintln!("reaction layout failed: {e:?}");
            }
        }
        let g = &self.g;
        if let Some(t) = &mut self.thread {
            for i in t.rows.lo..t.c.messages.len() {
                if t.rows.row(i).is_some()
                    && custom(&t.c.messages[i])
                    && let Err(e) = t.rows.replace(g, &t.c, i)
                {
                    eprintln!("reaction layout failed: {e:?}");
                }
            }
            self.dirty.thread = true;
        }
    }

    /// A picture arrived: every panel that may show it redraws (without
    /// forcing a full relayout of unaffected surfaces).
    pub fn avatars_changed(&mut self) {
        self.dirty.rail = true;
        self.dirty.sidebar = true;
        self.dirty.header = true;
        self.dirty.members = true;
        self.dirty.overlay = true;
        self.dirty.pins = true;
        self.dirty.settings = true;
        self.dirty.card = true;
        self.dirty.profile = true;
        self.dirty.suggest = true;
        self.dirty.thread = true;
        self.dirty.narrow = true;
        self.drawn = None;
        self.events |= crate::EV_ROWS;
        self.need = true;
    }
}
