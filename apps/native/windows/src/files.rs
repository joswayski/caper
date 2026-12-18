//! A message's attachments, as the egui client shows them: images and
//! videos as tiles (one framed tile, or a gallery of two or more), then
//! audio and other files as cards. Spoilers stay covered by a blurred,
//! striped cover until clicked, and a revealed one can be hidden again.
//! Images load through the shared media cache (`caper_client::media`),
//! which also refreshes expiring signed URLs and plays GIFs. Clicking a
//! ready video plays in the row; its expand button and ready images open
//! the media viewer with the gallery. Other files open in the browser.
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::list::Hover;
use crate::theme::*;
use caper_client::attachments::{frame_size, gallery, inline_source};
use caper_client::media::{ImageState, Media, Textures};
use caper_client::model::{Attachment, AttachmentKind, AttachmentStatus};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::*;
use windows_numerics::Matrix3x2;

pub const CARD_W: f32 = 280.0;
pub const CARD_H: f32 = 52.0;
const GAP: f32 = 8.0;
/// A covered spoiler file card's size, as in egui.
const COVER: (f32, f32) = (180.0, 100.0);

/// One-shot timer that releases `timeBeginPeriod(1)` after 1 s without frames.
pub const TIMER_FINE_RELEASE: usize = 63;

thread_local! {
    /// When a GIF frame was last scheduled and the HWND holding `TIMER_FINE_RELEASE`.
    static FINE_TIMERS: std::cell::Cell<Option<(Instant, isize)>> = const { std::cell::Cell::new(None) };
}

/// Arms timer `id` for a GIF frame due in `next`. Windows' default 15.6 ms
/// tick delivers a 20 ms frame's timer only after 31 ms, so GIFs played
/// slower and unevenly than in a browser. While frames are scheduled the
/// process asks for 1 ms timers, as browsers do while animating, and
/// `release_fine_timers` gives them back once none has been for a second.
pub fn arm_frame_timer(hwnd: windows::Win32::Foundation::HWND, id: usize, next: Duration) {
    use windows::Win32::UI::WindowsAndMessaging::SetTimer;
    if FINE_TIMERS
        .replace(Some((Instant::now(), hwnd.0 as isize)))
        .is_none()
    {
        unsafe { windows::Win32::Media::timeBeginPeriod(1) };
    }
    // Rounded up, so it never wakes just before the frame changes.
    let ms = next
        .as_micros()
        .div_ceil(1000)
        .clamp(1, u128::from(u32::MAX)) as u32;
    unsafe {
        SetTimer(Some(hwnd), id, ms, None);
        // Guarantee `timeEndPeriod(1)` runs even if the message loop stays parked in `WaitMessage`.
        SetTimer(Some(hwnd), TIMER_FINE_RELEASE, 1100, None);
    }
}

/// Ends `arm_frame_timer`'s 1 ms timers once no frame was scheduled for a
/// second (GIFs paused, scrolled away or closed). The message loop and
/// `TIMER_FINE_RELEASE` call it.
pub fn release_fine_timers() {
    if let Some((at, hwnd)) = FINE_TIMERS.get()
        && at.elapsed() > Duration::from_secs(1)
    {
        FINE_TIMERS.set(None);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                Some(windows::Win32::Foundation::HWND(hwnd as _)),
                TIMER_FINE_RELEASE,
            );
            windows::Win32::Media::timeEndPeriod(1);
        }
    }
}

/// Immediately releases `timeBeginPeriod(1)` (e.g. on minimize, deactivate,
/// or when animations stop).
pub fn release_fine_timers_now() {
    if let Some((_, hwnd)) = FINE_TIMERS.take() {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                Some(windows::Win32::Foundation::HWND(hwnd as _)),
                TIMER_FINE_RELEASE,
            );
            windows::Win32::Media::timeEndPeriod(1);
        }
    }
}

/// Direct2D bitmaps for the shared media cache.
pub struct D2d(pub ID2D1DeviceContext);

/// Uploads premultiplied (or opaque) BGRA pixels directly into `frame`
/// (reusing the bitmap when dimensions match) with zero CPU swizzle or scratch copy.
pub fn update_bgra(
    dc: &ID2D1DeviceContext,
    frame: &mut Option<ID2D1Bitmap1>,
    size: [usize; 2],
    bgra: &[u8],
) {
    if size[0] == 0 || size[1] == 0 || bgra.len() < size[0] * size[1] * 4 {
        return;
    }
    let (w, h) = (size[0] as u32, size[1] as u32);
    let expected = size[0] * size[1] * 4;
    let same = frame.as_ref().is_some_and(|b| unsafe {
        let s = b.GetPixelSize();
        s.width == w && s.height == h
    });
    match frame {
        Some(b) if same => unsafe {
            let _ = b.CopyFromMemory(None, bgra.as_ptr().cast(), w * 4);
        },
        _ => {
            *frame = crate::gfx::bitmap_on(dc, w, h, &bgra[..expected]).ok();
        }
    }
}

impl Textures for D2d {
    type Texture = ID2D1Bitmap1;
    type Id = usize;
    const PREMULTIPLIED_BGRA: bool = true;

    fn create(&mut self, _key: &str, image: &caper_client::Rgba) -> Option<ID2D1Bitmap1> {
        let (w, h) = (image.size[0].max(1) as u32, image.size[1].max(1) as u32);
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let size = D2D_SIZE_U {
            width: w,
            height: h,
        };
        unsafe {
            self.0
                .CreateBitmap(size, Some(image.pixels.as_ptr().cast()), w * 4, &props)
                .or_else(|_| {
                    // An image too large for the device: a 1×1 stand-in keeps
                    // the cache's bookkeeping simple.
                    self.0.CreateBitmap(
                        D2D_SIZE_U {
                            width: 1,
                            height: 1,
                        },
                        Some([0u8; 4].as_ptr().cast()),
                        4,
                        &props,
                    )
                })
                // Neither: the device is lost; the image shows as failed.
                .ok()
        }
    }

    fn update(&mut self, texture: &mut ID2D1Bitmap1, image: &caper_client::Rgba) {
        // Frames are converted to premultiplied BGRA once on the decode thread.
        unsafe {
            let _ = texture.CopyFromMemory(
                None,
                image.pixels.as_ptr().cast(),
                image.size[0] as u32 * 4,
            );
        }
    }

    fn id(texture: &ID2D1Bitmap1) -> usize {
        texture.as_raw() as usize
    }
}

/// One attachment's place in its row, relative to the files' top-left.
pub struct File {
    /// Its index in the message's attachments.
    pub index: usize,
    pub tile: bool,
    pub rect: D2D_RECT_F,
    /// A card's name and detail lines.
    pub name: Option<IDWriteTextLayout>,
    pub detail: Option<IDWriteTextLayout>,
    /// A voice message's player card (`playback`) and its transcript.
    pub voice: bool,
    pub transcript: Option<crate::playback::Transcript>,
}

/// A row's attachments: their places, the gallery's bounds (whose outer
/// corners are rounded) and the height they take.
#[derive(Default)]
pub struct Files {
    pub list: Vec<File>,
    pub gallery: Option<D2D_RECT_F>,
    pub height: f32,
}

pub fn media_kind(a: &Attachment) -> bool {
    matches!(a.kind, AttachmentKind::Image | AttachmentKind::Video)
}

/// Covered until revealed.
pub fn hidden(a: &Attachment, revealed: &HashSet<String>) -> bool {
    a.spoiler && !revealed.contains(&a.id)
}

/// An attachment as words, where no card speaks for it: an attachment-only
/// row's name and a forward preview. A hidden spoiler keeps its name hidden.
pub fn spoken(a: &Attachment, revealed: &HashSet<String>) -> String {
    if a.voice {
        return "Voice message".into();
    }
    let kind = match a.kind {
        AttachmentKind::Image => "Image",
        AttachmentKind::Video => "Video",
        AttachmentKind::Audio => "Audio",
        AttachmentKind::File => "File",
    };
    if hidden(a, revealed) {
        format!("Spoiler {}", kind.to_lowercase())
    } else {
        format!("{kind} · {}", a.name)
    }
}

pub fn processing_label(progress: Option<u8>) -> String {
    match progress {
        Some(percent) => format!("Processing {percent}%"),
        None => "Processing\u{2026}".into(),
    }
}

/// A file card's second line, as egui words it.
pub fn detail(a: &Attachment) -> String {
    let failed = !a.unavailable && a.status == AttachmentStatus::Failed;
    let processing = !a.unavailable && a.status == AttachmentStatus::Processing;
    if a.unavailable {
        "File removed".into()
    } else if failed {
        "Couldn't process this file".into()
    } else if processing {
        processing_label(a.progress)
    } else if a.kind == AttachmentKind::Audio {
        format!(
            "Audio \u{b7} {}",
            caper_client::uploads::format_bytes(a.size)
        )
    } else {
        caper_client::uploads::format_bytes(a.size)
    }
}

/// Whether clicking opens the attachment (a viewer, the browser or player).
pub fn clickable(a: &Attachment) -> bool {
    !a.unavailable && a.status == AttachmentStatus::Ready && a.url.is_some()
}

/// What screen readers hear for an attachment, as egui labels it.
pub fn label(a: &Attachment, revealed: &HashSet<String>) -> String {
    if hidden(a, revealed) {
        return "Reveal spoiler attachment".into();
    }
    let failed = a.status == AttachmentStatus::Failed;
    let processing = a.status == AttachmentStatus::Processing;
    if !media_kind(a) {
        return if clickable(a) {
            format!("Open {}", a.name)
        } else {
            format!("{}, {}", a.name, detail(a))
        };
    }
    if a.unavailable {
        format!("{}, File removed", a.name)
    } else if failed {
        format!("{}, Couldn't process this file", a.name)
    } else if processing {
        format!("{}, {}", a.name, processing_label(a.progress))
    } else if a.kind == AttachmentKind::Video && a.animated {
        format!("Play animation {}", a.name)
    } else if a.kind == AttachmentKind::Video {
        format!("Play {}", a.name)
    } else {
        format!("View {}", a.name)
    }
}

pub(crate) fn line(
    g: &Gfx,
    text: &str,
    format: &IDWriteTextFormat,
    w: f32,
) -> Result<IDWriteTextLayout> {
    let l = g.layout(&gfx::wide(text), format, w.max(1.0))?;
    crate::emoji::apply(&l, text, 12.0, 1.0)?;
    Ok(l)
}

/// The cards' text, laid out once per row build.
pub fn build(g: &Gfx, attachments: &[Attachment]) -> Result<Files> {
    let mut list = Vec::new();
    for (index, a) in attachments.iter().enumerate() {
        let tile = media_kind(a);
        let voice = crate::playback::is_voice(a);
        let transcript = if voice {
            crate::playback::transcript(g, a)?
        } else {
            None
        };
        let (name, detail) = if tile || voice {
            (None, None)
        } else {
            (
                Some(line(g, &a.name, &g.formats.file_name, CARD_W - 56.0)?),
                Some(line(g, &detail(a), &g.formats.file_detail, CARD_W - 56.0)?),
            )
        };
        list.push(File {
            index,
            tile,
            rect: rect(0.0, 0.0, 0.0, 0.0),
            name,
            detail,
            voice,
            transcript,
        });
    }
    // Media tiles first, then cards, as egui orders them.
    list.sort_by_key(|f| !f.tile);
    Ok(Files {
        list,
        gallery: None,
        height: 0.0,
    })
}

/// Places the attachments in a body `width` wide; returns their height.
pub fn place(
    files: &mut Files,
    attachments: &[Attachment],
    revealed: &HashSet<String>,
    width: f32,
) -> f32 {
    let tiles = files.list.iter().filter(|f| f.tile).count();
    let slots = gallery(tiles, width);
    files.gallery = slots
        .last()
        .map(|last| rect(0.0, 0.0, width.min(480.0), last[1] + last[3]));
    let mut y = 0.0;
    for (k, f) in files.list.iter_mut().filter(|f| f.tile).enumerate() {
        f.rect = match slots.get(k) {
            Some(&[x, sy, w, h]) => rect(x, sy, x + w, sy + h),
            None => {
                let [fw, fh] = frame_size(&attachments[f.index]);
                let s = (width / fw).clamp(0.1, 1.0);
                rect(0.0, 0.0, fw * s, fh * s)
            }
        };
        y = f32::max(y, f.rect.bottom);
    }
    if tiles > 0 {
        y += GAP;
    }
    // Cards wrap like egui's horizontal_wrapped row.
    let card_w = width.clamp(120.0, CARD_W).min(width.max(1.0));
    let (mut x, mut line_h, top) = (0.0_f32, 0.0_f32, y);
    let mut row_top = top;
    let mut any = false;
    for f in files.list.iter_mut().filter(|f| !f.tile) {
        any = true;
        let a = &attachments[f.index];
        let (w, h) = if hidden(a, revealed) {
            (COVER.0.min(width), COVER.1)
        } else if f.voice {
            let w = crate::playback::card_width(width);
            let open = revealed.contains(&crate::playback::expanded_key(&a.id));
            (w, crate::playback::place(f, w, open))
        } else {
            (card_w, CARD_H)
        };
        if x > 0.0 && x + w > width {
            x = 0.0;
            row_top += line_h + GAP;
            line_h = 0.0;
        }
        f.rect = rect(x, row_top, x + w, row_top + h);
        for l in [&f.name, &f.detail].into_iter().flatten() {
            unsafe {
                let _ = l.SetMaxWidth((w - 56.0).max(1.0));
            }
        }
        x += w + GAP;
        line_h = line_h.max(h);
    }
    if any {
        y = row_top + line_h + GAP;
    }
    files.height = (y - GAP).max(0.0);
    files.height
}

/// The "Hide spoiler" button on a revealed spoiler, in the same
/// coordinates as `bounds`.
pub fn hide_rect(bounds: D2D_RECT_F) -> (D2D_RECT_F, bool) {
    let width = 126.0_f32.min((bounds.right - bounds.left - 8.0).max(0.0));
    let compact = width < 116.0;
    let x = bounds.right - width - 4.0;
    let y = bounds.top + 4.0;
    (
        rect(x, y, x + width, y + if compact { 42.0 } else { 30.0 }),
        compact,
    )
}

/// What drawing attachments needs beyond the row: the media cache and its
/// bitmaps, which spoilers are revealed, whether GIFs play, and when the
/// next GIF frame is due.
pub struct Ctx<'a> {
    pub media: &'a mut Media<D2d>,
    pub tex: &'a mut D2d,
    pub playing: bool,
    pub now: Instant,
    pub unix: i64,
    pub next: Option<Duration>,
    /// Rows whose GIFs play, to redraw when the next frame is due.
    pub animated: Vec<usize>,
    /// The voice message loaded, as its card shows it.
    pub voice: Option<crate::playback::View>,
    pub video: Option<crate::video::View>,
    pub video_focus: Option<(String, crate::video::Part)>,
    /// The video whose link was just copied: its Copy link shows a check.
    pub video_copied: Option<String>,
    /// The link preview player that is playing: its row, card and picture.
    pub web_player: Option<(usize, usize, usize)>,
}

impl<'a> Ctx<'a> {
    pub fn new(media: &'a mut Media<D2d>, tex: &'a mut D2d) -> Self {
        Self {
            media,
            tex,
            playing: motion(),
            now: Instant::now(),
            unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64),
            next: None,
            animated: Vec::new(),
            voice: None,
            video: None,
            video_focus: None,
            video_copied: None,
            web_player: None,
        }
    }
}

static MOTION_CACHE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Clears the cached animation setting after `WM_SETTINGCHANGE`.
pub fn invalidate_motion() {
    MOTION_CACHE.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// Whether Windows animates (its reduced-motion setting is off), so GIFs play.
pub fn motion() -> bool {
    use std::sync::atomic::Ordering;
    match MOTION_CACHE.load(Ordering::Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut on as *mut windows::core::BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let enabled = on.as_bool();
    MOTION_CACHE.store(if enabled { 2 } else { 1 }, Ordering::Relaxed);
    enabled
}

pub(crate) fn alpha(dc: &ID2D1DeviceContext, c: u32, a: f32) -> Result<ID2D1SolidColorBrush> {
    unsafe { dc.CreateSolidColorBrush(&gfx::color(c, a), None) }
}

/// Fills `r` with `bmp` scaled to cover it, centred (egui's uv crop).
pub(crate) fn cover(
    dc: &ID2D1DeviceContext,
    bmp: &ID2D1Bitmap1,
    r: D2D_RECT_F,
    radius: f32,
) -> Result<()> {
    unsafe {
        let size = bmp.GetPixelSize();
        let (bw, bh) = (size.width.max(1) as f32, size.height.max(1) as f32);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let k = (w / bw).max(h / bh);
        let brush = dc.CreateBitmapBrush(
            bmp,
            Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
            }),
            None,
        )?;
        brush.SetTransform(&Matrix3x2 {
            M11: k,
            M12: 0.0,
            M21: 0.0,
            M22: k,
            M31: r.left + (w - bw * k) / 2.0,
            M32: r.top + (h - bh * k) / 2.0,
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
    Ok(())
}

fn centered(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    text: &str,
    r: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) -> Result<()> {
    let l = line(
        g,
        text,
        &g.formats.file_detail,
        (r.right - r.left - 12.0).max(1.0),
    )?;
    let m = gfx::metrics(&l);
    crate::text::draw(
        dc,
        &l,
        (r.left + r.right - m.widthIncludingTrailingWhitespace) / 2.0,
        (r.top + r.bottom - m.height) / 2.0,
        brush,
    );
    Ok(())
}

/// egui's spoiler badge: an eye-off icon and "Spoiler", with "Click to
/// reveal" under it on a cover.
/// Under the pointer (`lit`) it brightens, as web's.
fn badge(g: &Gfx, dc: &ID2D1DeviceContext, b: D2D_RECT_F, lit: bool) -> Result<()> {
    let (cx, cy) = ((b.left + b.right) / 2.0, (b.top + b.bottom) / 2.0);
    let w = 134.0_f32.min((b.right - b.left - 8.0).max(0.0));
    let r = rect(cx - w / 2.0, cy - 25.0, cx + w / 2.0, cy + 25.0);
    lit_button(g, dc, r, RADIUS_ITEM, lit);
    let y = r.top + 14.0;
    icons::draw(
        dc,
        Icon::EyeOff,
        rect(cx - 33.0, y - 7.0, cx - 19.0, y + 7.0),
        crate::theme::text(),
        1.0,
    );
    let l = line(g, "Spoiler", &g.formats.file_name, 1e6)?;
    crate::text::draw(
        dc,
        &l,
        cx - 13.0,
        y - gfx::metrics(&l).height / 2.0,
        &g.brushes.text,
    );
    let l = line(g, "Click to reveal", &g.formats.file_detail, 1e6)?;
    let m = gfx::metrics(&l);
    crate::text::draw(
        dc,
        &l,
        cx - m.widthIncludingTrailingWhitespace / 2.0,
        r.bottom - 12.0 - m.height / 2.0,
        &g.brushes.muted,
    );
    Ok(())
}

/// A spoiler's badge or Hide spoiler: blackout with a hairline at rest,
/// raised with a muted edge under the pointer, as web's.
fn lit_button(g: &Gfx, dc: &ID2D1DeviceContext, r: D2D_RECT_F, radius: f32, lit: bool) {
    if lit {
        fill_round(dc, r, radius, &g.brushes.raised);
        stroke_round(dc, r, radius, &g.brushes.muted);
    } else {
        fill_round(dc, r, radius, &g.brushes.blackout);
        stroke_round(dc, r, radius, &g.brushes.border);
    }
}

fn hide_button(g: &Gfx, dc: &ID2D1DeviceContext, bounds: D2D_RECT_F, lit: bool) -> Result<()> {
    let (r, compact) = hide_rect(bounds);
    lit_button(g, dc, r, RADIUS, lit);
    let text = if compact {
        "Hide\nspoiler"
    } else {
        "Hide spoiler"
    };
    let l = line(g, text, &g.formats.file_detail, 1e6)?;
    unsafe { l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
    let m = gfx::metrics(&l);
    let content = 14.0 + 6.0 + m.width;
    let x = (r.left + r.right - content) / 2.0;
    let cy = (r.top + r.bottom) / 2.0;
    icons::draw(
        dc,
        Icon::EyeOff,
        rect(x, cy - 7.0, x + 14.0, cy + 7.0),
        crate::theme::text(),
        1.0,
    );
    crate::text::draw(
        dc,
        &l,
        x + 20.0 - m.left,
        cy - m.height / 2.0,
        &g.brushes.text,
    );
    Ok(())
}

/// Draws row `row`'s attachments with their top-left at (x, y); `hover` is
/// the row's part under the pointer.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    files: &Files,
    attachments: &[Attachment],
    revealed: &HashSet<String>,
    mut ctx: Option<&mut Ctx>,
    row: usize,
    hover: Option<Hover>,
    x: f32,
    y: f32,
) -> Result<()> {
    let at = |r: D2D_RECT_F| rect(x + r.left, y + r.top, x + r.right, y + r.bottom);
    // The hover, when it is on attachment `k`.
    let on = |k: usize| {
        hover.filter(|h| matches!(h, Hover::File(j) | Hover::Hide(j) | Hover::Play(j) if *j == k))
    };
    let gallery = files.gallery.map(at);
    if let Some(b) = gallery {
        // Rounds only the gallery's outer corners: its tiles are clipped to it.
        unsafe {
            let factory = dc.GetFactory()?;
            let mask = factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                rect: b,
                radiusX: RADIUS_ITEM,
                radiusY: RADIUS_ITEM,
            })?;
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: b,
                geometricMask: std::mem::ManuallyDrop::new(Some(mask.cast()?)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&params, None);
            drop(std::mem::ManuallyDrop::into_inner(params.geometricMask));
        }
    }
    let mut result = Ok(());
    for f in files.list.iter().filter(|f| f.tile) {
        let radius = if gallery.is_some() { 0.0 } else { RADIUS_ITEM };
        if let Err(e) = tile(
            g,
            dc,
            &attachments[f.index],
            revealed,
            ctx.as_deref_mut(),
            row,
            at(f.rect),
            radius,
            on(f.index),
        ) {
            result = Err(e);
        }
    }
    if gallery.is_some() {
        unsafe { dc.PopLayer() };
    }
    result?;
    for f in files.list.iter().filter(|f| !f.tile) {
        card(
            g,
            dc,
            f,
            &attachments[f.index],
            revealed,
            ctx.as_deref_mut(),
            at(f.rect),
            on(f.index),
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn tile(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    a: &Attachment,
    revealed: &HashSet<String>,
    ctx: Option<&mut Ctx>,
    row: usize,
    r: D2D_RECT_F,
    radius: f32,
    hover: Option<Hover>,
) -> Result<()> {
    fill_round(dc, r, radius, &g.brushes.surface);
    if hidden(a, revealed) {
        return covered(
            g,
            dc,
            a,
            ctx,
            r,
            radius,
            matches!(hover, Some(Hover::File(_))),
        );
    }
    let processing = a.status == AttachmentStatus::Processing;
    let removed = a.unavailable;
    let failed = a.status == AttachmentStatus::Failed;
    let video = a.kind == AttachmentKind::Video;
    let mut shown = false;
    let mut failed_load = false;
    let playing = ctx.as_deref().and_then(|c| c.video.clone());
    let video_focus = ctx
        .as_deref()
        .and_then(|c| c.video_focus.as_ref())
        .and_then(|(id, p)| (id == &a.id).then_some(*p));
    let copied = ctx
        .as_deref()
        .is_some_and(|c| c.video_copied.as_deref() == Some(a.id.as_str()));
    if !removed
        && !failed
        && let Some(c) = ctx
    {
        let a = &c.media.resolve(a);
        c.media.visible(a, c.unix, c.now);
        // A ready GIF plays its original frames, not a still.
        let gif = !processing && a.content_type == "image/gif";
        let state = if gif {
            let (state, next) = c
                .media
                .gif(c.tex, &a.id, a.url.as_deref(), c.playing, c.now);
            if let Some(next) = next {
                c.next = Some(c.next.map_or(next, |n| n.min(next)));
                c.animated.push(row);
            }
            state
        } else {
            c.media.image(&a.id, inline_source(a))
        };
        failed_load = matches!(state, ImageState::Failed);
        if matches!(state, ImageState::Ready(_))
            && let Some(bmp) = c.media.texture(&a.id)
        {
            cover(dc, bmp, r, radius)?;
            shown = true;
        }
    }
    if removed || failed {
        fill_round(dc, r, radius, &g.brushes.surface);
        let text = if removed {
            "File removed"
        } else {
            "Processing failed"
        };
        centered(g, dc, text, r, &g.brushes.muted)?;
    } else if processing {
        if shown {
            fill_round(dc, r, radius, &alpha(dc, 0, 140.0 / 255.0)?);
        }
        let label = processing_label(a.progress);
        centered(g, dc, &label, r, &g.brushes.text)?;
    } else if !shown && failed_load && !video {
        let text = if a.preview_url.is_none() {
            "Open to view full size"
        } else {
            "Image unavailable"
        };
        centered(g, dc, text, r, &g.brushes.muted)?;
    }
    if !processing && !removed && !failed && video {
        if a.animated {
            // The looping MP4's poster: a GIF badge.
            let b = rect(r.left + 8.0, r.top + 8.0, r.left + 42.0, r.top + 28.0);
            fill_round(dc, b, RADIUS_SMALL, &alpha(dc, 0, 190.0 / 255.0)?);
            centered(g, dc, "GIF", b, &g.brushes.text)?;
        } else {
            // Centred on the picture, above the player's control bar; light
            // ink on the dark disc in every theme.
            let cy = if crate::video::playable(a) {
                (r.top + r.bottom - crate::video::BAR) / 2.0
            } else {
                (r.top + r.bottom) / 2.0
            };
            let cx = (r.left + r.right) / 2.0;
            unsafe {
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: windows_numerics::Vector2 { X: cx, Y: cy },
                        radiusX: 22.0,
                        radiusY: 22.0,
                    },
                    &alpha(dc, 0, 170.0 / 255.0)?,
                );
            }
            icons::draw(
                dc,
                Icon::Play,
                rect(cx - 8.5, cy - 10.0, cx + 11.5, cy + 10.0),
                crate::video::INK,
                1.0,
            );
        }
    }
    stroke_round(dc, r, radius, &g.brushes.border);
    if crate::video::playable(a) {
        let mask = unsafe {
            dc.GetFactory()?
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius,
                    radiusY: radius,
                })?
        };
        unsafe {
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: r,
                geometricMask: std::mem::ManuallyDrop::new(Some(mask.cast()?)),
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                ..Default::default()
            };
            dc.PushLayer(&params, None);
            drop(std::mem::ManuallyDrop::into_inner(params.geometricMask));
        }
        let result = crate::video::draw(g, dc, a, playing.as_ref(), video_focus, copied, r);
        unsafe {
            dc.PopLayer();
        }
        result?;
    }
    if a.spoiler {
        hide_button(g, dc, r, matches!(hover, Some(Hover::Hide(_))))?;
    }
    Ok(())
}

/// A covered spoiler: its blurred cover dimmed, diagonal stripes and the
/// badge, as in egui.
fn covered(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    a: &Attachment,
    ctx: Option<&mut Ctx>,
    r: D2D_RECT_F,
    radius: f32,
    lit: bool,
) -> Result<()> {
    fill_round(dc, r, radius, &g.brushes.surface);
    if let Some(c) = ctx
        && let a = &c.media.resolve(a)
        && matches!(c.media.spoiler(a), ImageState::Ready(_))
        && let Some(bmp) = c.media.texture(&caper_client::media::spoiler_key(&a.id))
    {
        cover(dc, bmp, r, radius)?;
        fill_round(dc, r, radius, &alpha(dc, 0, 70.0 / 255.0)?);
    }
    unsafe {
        dc.PushAxisAlignedClip(
            &rect(r.left + 2.0, r.top + 2.0, r.right - 2.0, r.bottom - 2.0),
            D2D1_ANTIALIAS_MODE_ALIASED,
        );
        let stripe = alpha(dc, 0xFFFFFF, 12.0 / 255.0)?;
        let h = r.bottom - r.top;
        let mut x = r.left - h;
        while x < r.right {
            dc.DrawLine(
                windows_numerics::Vector2 { X: x, Y: r.bottom },
                windows_numerics::Vector2 { X: x + h, Y: r.top },
                &stripe,
                1.0,
                None,
            );
            x += 12.0;
        }
        dc.PopAxisAlignedClip();
    }
    badge(g, dc, r, lit)
}

fn card(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    f: &File,
    a: &Attachment,
    revealed: &HashSet<String>,
    ctx: Option<&mut Ctx>,
    r: D2D_RECT_F,
    hover: Option<Hover>,
) -> Result<()> {
    if hidden(a, revealed) {
        return covered(
            g,
            dc,
            a,
            ctx,
            r,
            RADIUS_CARD,
            matches!(hover, Some(Hover::File(_))),
        );
    }
    if f.voice {
        let view = ctx.as_deref().and_then(|c| c.voice.as_ref());
        let play_lit = matches!(hover, Some(Hover::Play(_)));
        return crate::playback::draw(g, dc, f, a, view, revealed, r, play_lit);
    }
    fill_round(dc, r, RADIUS_CARD, &g.brushes.surface);
    // A file under the pointer takes a muted edge, as web's.
    let edge = if matches!(hover, Some(Hover::File(_))) && clickable(a) {
        &g.brushes.muted
    } else {
        &g.brushes.border
    };
    stroke_round(dc, r, RADIUS_CARD, edge);
    let failed = !a.unavailable && a.status == AttachmentStatus::Failed;
    let processing = !a.unavailable && a.status == AttachmentStatus::Processing;
    if !processing {
        icons::draw(
            dc,
            Icon::FileText,
            rect(r.left + 13.0, r.top + 16.0, r.left + 33.0, r.top + 36.0),
            if failed {
                crate::theme::error()
            } else {
                crate::theme::text_muted()
            },
            1.0,
        );
    }
    if let Some(l) = &f.name {
        crate::text::draw(dc, l, r.left + 44.0, r.top + 9.0, &g.brushes.text);
    }
    if let Some(l) = &f.detail {
        let brush = if failed {
            &g.brushes.error
        } else {
            &g.brushes.muted
        };
        crate::text::draw(dc, l, r.left + 44.0, r.top + 29.0, brush);
    }
    if a.spoiler {
        hide_button(g, dc, r, matches!(hover, Some(Hover::Hide(_))))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The window's side: redraws, clicks and UI Automation.

use crate::App;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

impl App {
    /// Images arrived or URLs changed: rows showing attachments redraw.
    pub fn media_changed(&mut self) {
        // The viewer's original arrived, or its URL was refreshed.
        if self.viewer.is_some() {
            self.viewer_changed();
        }
        self.inline_video_retry();
        // The composer's link card waits for its thumbnail.
        if self.preview_card().is_some() {
            self.dirty.composer = true;
            self.need = true;
        }
        if self.thread_preview_card().is_some() {
            self.dirty.thread_box = true;
            self.need = true;
        }
        if self.gifs.is_some() {
            self.dirty.gifs = true;
            self.need = true;
        }
        if self.thread.is_some() {
            self.dirty.thread = true;
            self.need = true;
        }
        if self.pins.is_some() {
            self.dirty.pins = true;
            self.need = true;
        }
        if self.dialog.as_ref().is_some_and(|d| d.forwarding.is_some()) {
            self.dirty.overlay = true;
            self.need = true;
        }
        if self.c.messages.iter().any(|m| {
            !m.attachments.is_empty()
                || !m.embeds.is_empty()
                || m.forward.is_some()
                || !m.links.is_empty()
        }) {
            self.drawn = None;
            self.events |= crate::EV_ROWS;
            self.need = true;
        }
    }

    /// After drawing rows: when the next GIF frame is due, and a quick poll
    /// while loads wait to start or URLs to refresh. A strip knows only its
    /// own rows, so rows other strips armed stay armed, and the timer wakes
    /// for whichever frame is due first.
    pub fn media_drawn(&mut self, next: Option<Duration>, animated: Vec<usize>, busy: bool) {
        unsafe {
            if let Some(next) = next {
                for row in animated {
                    if !self.gif_rows.contains(&row) {
                        self.gif_rows.push(row);
                    }
                }
                let visible = self.visible_rows();
                if self.gif_rows.iter().any(|r| visible.contains(r)) {
                    if !self.gifs_watched() {
                        self.gifs_paused = true;
                    } else {
                        let due = Instant::now() + next;
                        if self.gif_due.is_none_or(|d| due < d) {
                            self.gif_due = Some(due);
                            arm_frame_timer(self.hwnd, crate::TIMER_MEDIA, next);
                        }
                    }
                }
            }
            if busy {
                SetTimer(Some(self.hwnd), crate::TIMER_LIVE, 100, None);
            }
        }
    }

    /// Whether anyone can watch GIFs advance: Caper in front, not
    /// minimized, and not covered by the viewer or Settings.
    pub fn gifs_watched(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, IsIconic, IsWindowVisible,
        };
        self.viewer.is_none()
            && self.settings.is_none()
            && unsafe {
                GetForegroundWindow() == self.hwnd
                    && !IsIconic(self.hwnd).as_bool()
                    && IsWindowVisible(self.hwnd).as_bool()
            }
    }

    /// Unwatched GIFs hold their frame: the step stops until
    /// `resume_gifs` instead of redrawing rows nobody sees.
    pub(crate) fn pause_gifs(&mut self) -> bool {
        if self.gifs_watched() {
            return false;
        }
        self.gifs_paused = true;
        true
    }

    /// Caper came to the front, or the viewer or Settings closed: paused
    /// GIFs, in the channel, a thread and the picker, carry on.
    pub fn resume_gifs(&mut self) {
        if !std::mem::take(&mut self.gifs_paused) {
            return;
        }
        // The rows still waiting for a frame: their next one, at once.
        self.redraw.extend(std::mem::take(&mut self.gif_rows));
        self.dirty.thread |= self.thread.is_some();
        self.dirty.gifs |= self.gifs.is_some();
        self.dirty.pins |= self.pins.is_some();
        // Animated avatars in the rail, sidebar, members, and open overlays, likewise.
        let panels = std::mem::take(&mut self.avatar_panels);
        self.dirty.rail |= panels.rail;
        self.dirty.sidebar |= panels.sidebar;
        self.dirty.members |= panels.members;
        self.dirty.overlay |= panels.overlay;
        self.dirty.pins |= panels.pins;
        self.dirty.settings |= panels.settings;
        self.dirty.card |= panels.card;
        self.dirty.profile |= panels.profile;
        self.dirty.suggest |= panels.suggest;
        self.need = true;
    }

    pub fn next_gif_frame(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), crate::TIMER_MEDIA);
        }
        self.gif_due = None;
        if self.pause_gifs() {
            return;
        }
        // Only redraw animated rows currently intersecting the visible viewport;
        // rows sitting in the pre-rendered offscreen margin stay parked until
        // scrolling brings them into view.
        let visible = self.visible_rows();
        let rows = std::mem::take(&mut self.gif_rows);
        let mut redraw_any = false;
        for row in rows {
            if visible.contains(&row) {
                self.redraw.push(row);
                redraw_any = true;
            } else if row >= self.rows.lo && self.rows.row(row).is_some() {
                self.gif_rows.push(row);
            }
        }
        if redraw_any {
            self.need = true;
        }
    }

    /// The channel row and attachment under client point (x, y), and
    /// whether it is on a revealed spoiler's "Hide spoiler".
    pub fn file_at(&self, x: f32, y: f32) -> Option<(usize, usize, bool)> {
        if self.live.is_none() || !self.in_history(x, y) {
            return None;
        }
        let ay = self.scroll_top + (y - self.history_y()) as f64;
        let i = self.rows.row_at(ay)?;
        let m = self.c.messages.get(i)?;
        let ry = (ay - self.rows.top[i]) as f32;
        let (k, hide) = self.rows.file_at(i, m.grouped, x - self.list_x(), ry)?;
        let a = &m.attachments[k];
        Some((i, k, hide && a.spoiler && !hidden(a, &m.revealed)))
    }

    /// Row `i`'s attachment `k` in client DIPs, while the row is laid out.
    pub fn file_rect(&self, i: usize, k: usize) -> Option<crate::overlay::Rect> {
        if self.live.is_none() || i < self.rows.lo || i >= self.rows.len() {
            return None;
        }
        let r = self.rows.file_rect(i, self.c.messages.get(i)?.grouped, k)?;
        let y = self.history_y() + (self.rows.top[i] - self.scroll_top) as f32;
        Some((
            self.list_x() + r.left,
            y + r.top,
            r.right - r.left,
            r.bottom - r.top,
        ))
    }

    /// The channel row's fenced code block Copy pill under client point (x, y).
    pub fn code_copy_at(&self, x: f32, y: f32) -> Option<String> {
        if !self.in_history(x, y) {
            return None;
        }
        let ay = self.scroll_top + (y - self.history_y()) as f64;
        let i = self.rows.row_at(ay)?;
        let grouped = self.c.messages.get(i)?.grouped;
        let ry = (ay - self.rows.top[i]) as f32;
        self.rows.code_copy_at(i, grouped, x - self.list_x(), ry)
    }

    /// The channel row's hidden text spoiler under client point (x, y):
    /// its row and its index in the row's spoilers.
    pub fn spoiler_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if !self.in_history(x, y) {
            return None;
        }
        let ay = self.scroll_top + (y - self.history_y()) as f64;
        let i = self.rows.row_at(ay)?;
        let grouped = self.c.messages.get(i)?.grouped;
        let ry = (ay - self.rows.top[i]) as f32;
        let k = self.rows.spoiler_at(i, grouped, x - self.list_x(), ry)?;
        Some((i, k))
    }

    /// Row `i`'s spoiler `k` in client DIPs, while the row is laid out.
    pub fn spoiler_rect(&self, i: usize, k: usize) -> Option<crate::overlay::Rect> {
        if i < self.rows.lo || i >= self.rows.len() {
            return None;
        }
        let r = self
            .rows
            .spoiler_rect(i, self.c.messages.get(i)?.grouped, k)?;
        let y = self.history_y() + (self.rows.top[i] - self.scroll_top) as f32;
        Some((
            self.list_x() + r.left,
            y + r.top,
            r.right - r.left,
            r.bottom - r.top,
        ))
    }

    /// Reveals row `i`'s hidden text spoiler `k` (its neighbouring spoiler
    /// runs with it) for as long as the message is shown.
    pub fn reveal_spoiler(&mut self, i: usize, k: usize) {
        let Some(&(start, _, true)) = self.rows.row(i).and_then(|r| r.spoilers.get(k)) else {
            return;
        };
        let Some(m) = self.c.messages.get_mut(i) else {
            return;
        };
        m.revealed.insert(crate::list::spoiler_key(start));
        match self.rows.replace(&self.g, &self.c, i) {
            Ok(true) => self.drawn = None,
            Ok(false) => self.redraw.push(i),
            Err(e) => eprintln!("spoiler layout failed: {e:?}"),
        }
        self.events |= crate::EV_ROWS;
        self.need = true;
    }

    /// Row `i`'s attachments in reading order, while laid out.
    pub fn file_ids(&self, i: usize) -> Vec<usize> {
        if self.live.is_none() || i < self.rows.lo {
            return Vec::new();
        }
        self.rows
            .row(i)
            .map(|r| r.files.list.iter().map(|f| f.index).collect())
            .unwrap_or_default()
    }

    pub fn file_label(&self, i: usize, k: usize) -> String {
        if let Some(a) = self.c.messages.get(i).and_then(|m| m.attachments.get(k))
            && crate::playback::is_voice(a)
        {
            let playing = self
                .playback
                .view()
                .is_some_and(|v| v.id == a.id && v.playing);
            return if playing {
                "Pause voice message"
            } else {
                "Play voice message"
            }
            .into();
        }
        self.c
            .messages
            .get(i)
            .and_then(|m| Some(label(m.attachments.get(k)?, &m.revealed)))
            .unwrap_or_default()
    }

    /// A click (or UIA Invoke) on attachment `k` of row `i`: reveals a
    /// spoiler, hides it again from its button, or opens the file.
    pub fn file_activate(&mut self, i: usize, k: usize, hide: bool) {
        let Some(m) = self.c.messages.get_mut(i) else {
            return;
        };
        let Some(a) = m.attachments.get(k).cloned() else {
            return;
        };
        let changed = if hidden(&a, &m.revealed) {
            m.revealed.insert(a.id.clone())
        } else if hide && a.spoiler {
            m.revealed.remove(&a.id)
        } else {
            false
        };
        if changed {
            match self.rows.replace(&self.g, &self.c, i) {
                Ok(true) => self.drawn = None,
                Ok(false) => self.redraw.push(i),
                Err(e) => eprintln!("attachment layout failed: {e:?}"),
            }
            self.events |= crate::EV_ROWS;
            self.need = true;
            return;
        }
        // A voice message plays in place; it never opens elsewhere.
        if crate::playback::is_voice(&a) {
            return self.voice_message_activate(i, k, crate::playback::Part::Play);
        }
        if !clickable(&a) {
            return;
        }
        if crate::video::playable(&a) {
            return self.video_activate(crate::video::Control {
                thread: false,
                forward: false,
                row: i,
                file: k,
                part: crate::video::Part::Play,
            });
        }
        // Images and videos open in the viewer with the rest of the
        // message's media; other files open in the browser, after a
        // refresh when the URL expires.
        if crate::viewer::viewable(&a) {
            let (items, index) = crate::viewer::gallery(&m.attachments, &m.revealed, &a.id);
            return self.open_viewer(items, index);
        }
        let Some(live) = &mut self.live else { return };
        let a = live.media.resolve(&a);
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        if let Some(url) = live.media.open(&a, unix) {
            crate::open_link(&url);
        }
        if let Err(e) = self.drain_live() {
            eprintln!("attachment open failed: {e:?}");
        }
    }
}
