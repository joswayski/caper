//! Twemoji artwork for emoji in text, from the shared sheets
//! (`shared/emoji`), matched per grapheme exactly like the egui client's
//! `emoji::inline`. Each match becomes a DirectWrite inline object that
//! draws its sheet cell, so emoji look the same on every client and never go
//! through the colour-font rasterizer.
use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;
use std::ops::Range;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::*;

pub use caper_client::custom_emoji::CustomEmoji;
pub use caper_client::emoji::{CATEGORIES, Entry, find, picker_choices};

pub const CELL: u32 = caper_client::emoji::CELL_EDGE;

/// UTF-16 ranges of the emoji graphemes in `text`, with their artwork,
/// from the shared matcher (`caper_client::emoji::inline`). Plain ASCII is
/// never an emoji, and a text-default character without its U+FE0F stays
/// text, like web.
pub fn inline(text: &str) -> Vec<(Range<usize>, &'static Entry)> {
    let found = caper_client::emoji::inline(text);
    let (mut byte, mut pos16) = (0, 0);
    let mut at16 = |to: usize| {
        pos16 += text[byte..to].encode_utf16().count();
        byte = to;
        pos16
    };
    found
        .into_iter()
        .map(|(r, entry)| (at16(r.start)..at16(r.end), entry))
        .collect()
}

/// Emoji artwork in use, copied cell by cell out of the sheets into small
/// atlas pages on the GPU: a whole sheet (16 MiB decoded) is never kept, only
/// the 128 px cells that were drawn.
struct Atlas {
    wic: IWICImagingFactory,
    pages: Vec<ID2D1Bitmap1>,
    cells: HashMap<(usize, u32, u32), Option<(usize, u32, u32)>>,
    next: u32,
}

/// Each cell sits inside a transparent gutter of this many pixels: drawing a
/// cell well below its 128 px (the picker's 22 px category icons) samples
/// beyond its source rectangle, which would otherwise pull in slivers of the
/// neighbouring emoji.
const GUTTER: u32 = 16;
const SLOT: u32 = CELL + 2 * GUTTER;
const PAGE: u32 = SLOT * 4;
const PER_PAGE: u32 = (PAGE / SLOT) * (PAGE / SLOT);
/// 1.56 MiB of GPU memory per page, allocated as needed: 512 emoji in all,
/// several pickers' worth.
const MAX_PAGES: u32 = 32;

/// A whole decoded sheet: its stride, its pixels, and whether the current
/// [`batch`] has used it.
struct Sheet {
    stride: usize,
    px: Vec<u8>,
    used: bool,
}

thread_local! {
    static ATLAS: RefCell<Option<Atlas>> = const { RefCell::new(None) };
    /// Whole sheets decoded during a [`batch`]: kept while the picker that
    /// draws them stays open, so scrolling it does not decode them again.
    static SHEETS_OPEN: RefCell<HashMap<usize, Sheet>> = RefCell::new(HashMap::new());
    static IN_BATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f`, which may draw many new emoji (a page of the reaction picker):
/// each sheet it needs is decoded once, instead of once per cell. Sheets it
/// used stay decoded for the next batch, until [`release_sheets`]; the rest
/// are freed.
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    SHEETS_OPEN.with_borrow_mut(|s| s.values_mut().for_each(|sheet| sheet.used = false));
    IN_BATCH.set(true);
    let r = f();
    IN_BATCH.set(false);
    SHEETS_OPEN.with_borrow_mut(|s| s.retain(|_, sheet| sheet.used));
    r
}

/// Decodes each touched emoji sprite sheet at most once during a single paint
/// pass, then drops sheets opened solely by this pass so idle memory stays zero.
pub fn paint_batch<R>(f: impl FnOnce() -> R) -> R {
    if IN_BATCH.get() {
        return f();
    }
    struct Guard(std::collections::HashSet<usize>);
    impl Drop for Guard {
        fn drop(&mut self) {
            IN_BATCH.set(false);
            SHEETS_OPEN.with_borrow_mut(|s| s.retain(|k, _| self.0.contains(k)));
        }
    }
    let had: std::collections::HashSet<usize> =
        SHEETS_OPEN.with_borrow(|s| s.keys().copied().collect());
    IN_BATCH.set(true);
    let _guard = Guard(had);
    f()
}

/// Frees the sheets [`batch`] kept: the picker closed. Also drops an enlarged
/// emoji GPU atlas so browsing the picker does not leave tens of MiB of VRAM
/// pinned while chat sits idle; visible chat emoji repopulate 1-2 pages on draw.
pub fn release_sheets() {
    SHEETS_OPEN.with_borrow_mut(|s| *s = HashMap::new());
    ATLAS.with_borrow_mut(|a| {
        if a.as_ref().is_some_and(|atlas| atlas.pages.len() > 2) {
            *a = None;
        }
    });
}

/// Frees the emoji artwork on the GPU and any decoded sheets while the window
/// is hidden; whatever is drawn next copies its cells in again.
pub fn release() {
    release_sheets();
    ATLAS.with_borrow_mut(|a| *a = None);
}

/// The converter for a whole sheet in premultiplied BGRA.
fn sheet_source(wic: &IWICImagingFactory, sheet: usize) -> Option<IWICFormatConverter> {
    // Straight BGRA, the format WIC's PNG decoder produced for the sheets, so
    // the converter premultiplies exactly as before.
    let mut px = caper_client::emoji::sheet_rgba(sheet)?;
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let edge = caper_client::emoji::SHEET_EDGE;
    unsafe {
        let bitmap = wic
            .CreateBitmapFromMemory(edge, edge, &GUID_WICPixelFormat32bppBGRA, edge * 4, &px)
            .ok()?;
        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &bitmap,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        Some(converter)
    }
}

/// `entry`'s cell out of its whole decoded sheet: decoding it inside a
/// [`batch`], else only from a sheet a batch kept.
fn batched_cell(wic: &IWICImagingFactory, entry: &Entry) -> Option<Vec<u8>> {
    SHEETS_OPEN.with_borrow_mut(|sheets| {
        let sheet = match sheets.entry(entry.sheet) {
            Slot::Occupied(open) => open.into_mut(),
            Slot::Vacant(slot) => {
                if !IN_BATCH.get() {
                    return None;
                }
                let source = sheet_source(wic, entry.sheet)?;
                let (mut w, mut h) = (0, 0);
                unsafe { source.GetSize(&mut w, &mut h).ok()? };
                let mut px = vec![0u8; (w * h * 4) as usize];
                unsafe { source.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()? };
                slot.insert(Sheet {
                    stride: w as usize * 4,
                    px,
                    used: false,
                })
            }
        };
        sheet.used |= IN_BATCH.get();
        let stride = sheet.stride;
        let mut px = Vec::with_capacity((CELL * CELL * 4) as usize);
        for row in 0..CELL as usize {
            let start = (entry.y as usize + row) * stride + entry.x as usize * 4;
            px.extend_from_slice(sheet.px.get(start..start + CELL as usize * 4)?);
        }
        Some(px)
    })
}

/// The account's quick reactions and their cells (premultiplied BGRA),
/// decoded ahead on a thread of their own ([`warm`]). The message toolbar
/// would otherwise decode them on the UI thread on its first hover, and again
/// after each return from the tray, which frees the atlas. About 200 KiB.
type Warm = (Vec<String>, Vec<((usize, u32, u32), Vec<u8>)>);
static WARM: std::sync::Mutex<Warm> = std::sync::Mutex::new((Vec::new(), Vec::new()));

/// Decodes `emoji`'s cells in the background, in place of the last list's.
pub fn warm(emoji: Vec<String>) {
    let lock = || {
        WARM.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    if lock().0 == emoji {
        return;
    }
    std::thread::spawn(move || {
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return;
        }
        let cells = unsafe {
            CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )
        }
        .map(|wic| {
            emoji
                .iter()
                .filter_map(|text| find(text))
                .filter_map(|entry| {
                    Some(((entry.sheet, entry.x, entry.y), sheet_cell(&wic, entry)?))
                })
                .collect()
        });
        if let Ok(cells) = cells {
            *lock() = (emoji, cells);
        }
        unsafe { CoUninitialize() };
    });
}

/// Decodes only `entry`'s cell of its sheet (premultiplied BGRA).
fn decode_cell(wic: &IWICImagingFactory, entry: &Entry) -> Option<Vec<u8>> {
    let key = (entry.sheet, entry.x, entry.y);
    let warm = WARM
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, px)) = warm.1.iter().find(|(cell, _)| *cell == key) {
        return Some(px.clone());
    }
    drop(warm);
    if let Some(px) = batched_cell(wic, entry) {
        return Some(px);
    }
    sheet_cell(wic, entry)
}

/// `entry`'s cell, decoded from its sheet.
fn sheet_cell(wic: &IWICImagingFactory, entry: &Entry) -> Option<Vec<u8>> {
    unsafe {
        let converter = sheet_source(wic, entry.sheet)?;
        let mut px = vec![0u8; (CELL * CELL * 4) as usize];
        let r = WICRect {
            X: entry.x as i32,
            Y: entry.y as i32,
            Width: CELL as i32,
            Height: CELL as i32,
        };
        converter.CopyPixels(&r, CELL * 4, &mut px).ok()?;
        Some(px)
    }
}

impl Atlas {
    /// The atlas page and position of `entry`'s cell, copying it in on first use.
    fn cell(&mut self, dc: &ID2D1DeviceContext, entry: &Entry) -> Option<(usize, u32, u32)> {
        let key = (entry.sheet, entry.x, entry.y);
        if let Some(c) = self.cells.get(&key) {
            return *c;
        }
        let slot = self.decode_into(dc, entry);
        self.cells.insert(key, slot);
        slot
    }

    fn decode_into(&mut self, dc: &ID2D1DeviceContext, entry: &Entry) -> Option<(usize, u32, u32)> {
        let px = decode_cell(&self.wic, entry)?;
        // Browsing the whole picker would otherwise keep every emoji (about
        // 230 MiB): past the cap, start over with the ones drawn from now on.
        // Draws already issued hold their own reference to a dropped page.
        if self.next == MAX_PAGES * PER_PAGE {
            self.pages.clear();
            self.cells.clear();
            self.next = 0;
        }
        let (page, i) = ((self.next / PER_PAGE) as usize, self.next % PER_PAGE);
        if page == self.pages.len() {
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
            // Cleared, so the gutters are transparent rather than undefined.
            let clear = vec![0u8; (PAGE * PAGE * 4) as usize];
            self.pages.push(unsafe {
                dc.CreateBitmap(
                    D2D_SIZE_U {
                        width: PAGE,
                        height: PAGE,
                    },
                    Some(clear.as_ptr().cast()),
                    PAGE * 4,
                    &props,
                )
                .ok()?
            });
        }
        let (x, y) = (
            (i % (PAGE / SLOT)) * SLOT + GUTTER,
            (i / (PAGE / SLOT)) * SLOT + GUTTER,
        );
        let dst = D2D_RECT_U {
            left: x,
            top: y,
            right: x + CELL,
            bottom: y + CELL,
        };
        unsafe {
            self.pages[page]
                .CopyFromMemory(Some(&dst), px.as_ptr().cast(), CELL * 4)
                .ok()?
        };
        self.next += 1;
        Some((page, x, y))
    }
}

/// Draws `entry`'s artwork into `dest` (DIPs).
pub fn draw(dc: &ID2D1DeviceContext, entry: &Entry, dest: D2D_RECT_F) {
    draw_with(dc, entry, dest, 1.0);
}

/// Draws `entry`'s artwork into `dest` (DIPs) at `opacity`.
pub fn draw_with(dc: &ID2D1DeviceContext, entry: &Entry, dest: D2D_RECT_F, opacity: f32) {
    // A batch keeps the sheets of everything it shows, copied in or not, so
    // their neighbours scrolling into view need no decode.
    if IN_BATCH.get() {
        SHEETS_OPEN.with_borrow_mut(|s| {
            if let Some(sheet) = s.get_mut(&entry.sheet) {
                sheet.used = true;
            }
        });
    }
    let found = ATLAS.with(|a| {
        let mut a = a.borrow_mut();
        if a.is_none() {
            let wic = unsafe {
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?
            };
            *a = Some(Atlas {
                wic,
                pages: Vec::new(),
                cells: HashMap::new(),
                next: 0,
            });
        }
        let atlas = a.as_mut()?;
        let (page, x, y) = atlas.cell(dc, entry)?;
        Some((atlas.pages[page].clone(), x, y))
    });
    if let Some((bmp, x, y)) = found {
        let src = D2D_RECT_F {
            left: x as f32,
            top: y as f32,
            right: (x + CELL) as f32,
            bottom: (y + CELL) as f32,
        };
        unsafe {
            dc.DrawBitmap(
                &bmp,
                Some(&dest),
                opacity,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                Some(&src),
                None,
            )
        };
    }
}
/// One emoji inside a DirectWrite layout: a `size`-DIP square sitting on the
/// baseline like a capital letter, as wide as `size` plus `pad` either side.
#[implement(IDWriteInlineObject)]
pub struct Inline {
    pub entry: &'static Entry,
    pub size: f32,
    pub pad: f32,
    pub baseline: f32,
}

impl IDWriteInlineObject_Impl for Inline_Impl {
    fn Draw(
        &self,
        _: *const core::ffi::c_void,
        _: Ref<IDWriteTextRenderer>,
        x: f32,
        y: f32,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        crate::text::with_current_dc(|dc| {
            draw(
                dc,
                self.entry,
                D2D_RECT_F {
                    left: x + self.pad,
                    top: y,
                    right: x + self.pad + self.size,
                    bottom: y + self.size,
                },
            )
        });
        Ok(())
    }

    fn GetMetrics(&self) -> Result<DWRITE_INLINE_OBJECT_METRICS> {
        Ok(DWRITE_INLINE_OBJECT_METRICS {
            width: self.size + 2.0 * self.pad,
            height: self.size,
            baseline: self.baseline,
            supportsSideways: false.into(),
        })
    }

    fn GetOverhangMetrics(&self) -> Result<DWRITE_OVERHANG_METRICS> {
        Ok(DWRITE_OVERHANG_METRICS::default())
    }

    fn GetBreakConditions(
        &self,
        before: *mut DWRITE_BREAK_CONDITION,
        after: *mut DWRITE_BREAK_CONDITION,
    ) -> Result<()> {
        unsafe {
            *before = DWRITE_BREAK_CONDITION_NEUTRAL;
            *after = DWRITE_BREAK_CONDITION_NEUTRAL;
        }
        Ok(())
    }
}

/// Where a custom emoji's picture goes in reaction text: [`apply_custom`]
/// draws it over this character.
pub const OBJECT: char = '\u{FFFC}';

/// A reaction's emoji as layout text: [`OBJECT`] for a custom emoji whose
/// picture is ready (starting its load otherwise), else its `:name:`; a
/// standard emoji as itself (drawn by [`apply`]).
pub fn reaction_text(emoji: &str, custom: Option<&CustomEmoji>) -> String {
    match custom {
        Some(c)
            if caper_client::custom_emoji::is_custom(emoji) && crate::avatars::emoji_ready(c) =>
        {
            OBJECT.to_string()
        }
        _ => caper_client::custom_emoji::label(emoji, custom),
    }
}

/// One custom emoji inside a DirectWrite layout, drawn whole from the
/// picture cache (`avatars::draw_emoji`) like [`Inline`] draws Twemoji.
#[implement(IDWriteInlineObject)]
pub struct CustomInline {
    pub emoji: CustomEmoji,
    pub size: f32,
    pub pad: f32,
    pub baseline: f32,
}

impl IDWriteInlineObject_Impl for CustomInline_Impl {
    fn Draw(
        &self,
        _: *const core::ffi::c_void,
        _: Ref<IDWriteTextRenderer>,
        x: f32,
        y: f32,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        crate::text::with_current_dc(|dc| {
            crate::avatars::draw_emoji(
                dc,
                &self.emoji,
                D2D_RECT_F {
                    left: x + self.pad,
                    top: y,
                    right: x + self.pad + self.size,
                    bottom: y + self.size,
                },
            );
        });
        Ok(())
    }

    fn GetMetrics(&self) -> Result<DWRITE_INLINE_OBJECT_METRICS> {
        Ok(DWRITE_INLINE_OBJECT_METRICS {
            width: self.size + 2.0 * self.pad,
            height: self.size,
            baseline: self.baseline,
            supportsSideways: false.into(),
        })
    }

    fn GetOverhangMetrics(&self) -> Result<DWRITE_OVERHANG_METRICS> {
        Ok(DWRITE_OVERHANG_METRICS::default())
    }

    fn GetBreakConditions(
        &self,
        before: *mut DWRITE_BREAK_CONDITION,
        after: *mut DWRITE_BREAK_CONDITION,
    ) -> Result<()> {
        unsafe {
            *before = DWRITE_BREAK_CONDITION_NEUTRAL;
            *after = DWRITE_BREAK_CONDITION_NEUTRAL;
        }
        Ok(())
    }
}

/// Baseline offset for an inline emoji of height `size` beside `font_size`
/// text, placing the emoji's vertical centre at the text's cap-height middle
/// (~0.35 em above the baseline) so larger custom emoji stay centred with
/// their count instead of pushing it downward.
fn inline_baseline(size: f32, font_size: f32) -> f32 {
    (size * 0.5 + font_size * 0.35).min(size)
}

/// Draws `customs`, in order, over each [`OBJECT`] in `text` (from
/// [`reaction_text`]), `scale` times the font size and `custom_scale` times
/// that again, then Twemoji as [`apply`].
pub fn apply_reactions(
    layout: &IDWriteTextLayout,
    text: &str,
    customs: &[CustomEmoji],
    font_size: f32,
    scale: f32,
    custom_scale: f32,
) -> Result<()> {
    let size = font_size * scale * custom_scale;
    let baseline = inline_baseline(size, font_size);
    let mut customs = customs.iter();
    for (at, unit) in (0u32..).zip(text.encode_utf16()) {
        if unit == OBJECT as u16
            && let Some(emoji) = customs.next()
        {
            let obj: IDWriteInlineObject = CustomInline {
                emoji: emoji.clone(),
                size,
                pad: 0.5,
                baseline,
            }
            .into();
            unsafe {
                layout.SetInlineObject(
                    &obj,
                    DWRITE_TEXT_RANGE {
                        startPosition: at,
                        length: 1,
                    },
                )?
            };
        }
    }
    apply(layout, text, font_size, scale).map(|_| ())
}

/// Replaces every emoji grapheme of `text` in `layout` with its artwork,
/// `scale` times the font size. Returns the matched ranges.
pub fn apply(
    layout: &IDWriteTextLayout,
    text: &str,
    font_size: f32,
    scale: f32,
) -> Result<Vec<Range<usize>>> {
    let size = font_size * scale;
    let baseline = inline_baseline(size, font_size);
    let mut out = Vec::new();
    for (r, entry) in inline(text) {
        // Sit the square so its centre is near the cap-height middle of the text around it.
        let obj: IDWriteInlineObject = Inline {
            entry,
            size,
            pad: 0.5,
            baseline,
        }
        .into();
        unsafe {
            layout.SetInlineObject(
                &obj,
                DWRITE_TEXT_RANGE {
                    startPosition: r.start as u32,
                    length: (r.end - r.start) as u32,
                },
            )?
        };
        out.push(r);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_like_the_egui_client() {
        // A skin-tone sequence and a ZWJ family are one emoji each, at their UTF-16 positions.
        let found = inline("hi 🙌🏽 and 👨‍👩‍👧!");
        let ranges: Vec<_> = found.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, vec![3..7, 12..20]);
        // Text-default characters stay text without U+FE0F, and become emoji with it.
        assert!(inline("© ™ ♥").is_empty());
        assert_eq!(inline("♥\u{fe0f}").len(), 1);
        // Digits and '#' are never emoji on their own.
        assert!(inline("#1 ünïcödé").is_empty());
    }

    #[test]
    fn inline_baseline_centres_larger_custom_emoji_on_cap_middle() {
        // Custom reaction chip (19.8 DIP beside 12 DIP count): centre sits
        // 0.35 * 12 = 4.2 DIP above the baseline, leaving balanced overhang.
        let b = inline_baseline(19.8, 12.0);
        assert!((b - 14.1).abs() < 1e-4, "got {b}");
        assert!(((b - 19.8 / 2.0) - 12.0 * 0.35).abs() < 1e-4);
        // Never exceeds the emoji's own height when the emoji is smaller than the font.
        assert_eq!(inline_baseline(6.0, 20.0), 6.0);
    }
}
