//! Devices and shared drawing resources: a D3D11 device shared by Direct2D
//! and DirectComposition, DirectWrite with Inrond 40 in an in-memory font
//! collection, WIC for images, and the theme's brushes and text formats.
use crate::theme;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::*;
use windows_numerics::Matrix3x2;

pub fn color(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 0xff) as f32 / 255.0,
        g: ((c >> 8) & 0xff) as f32 / 255.0,
        b: (c & 0xff) as f32 / 255.0,
        a,
    }
}

pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub struct Brushes {
    pub text: ID2D1SolidColorBrush,
    pub muted: ID2D1SolidColorBrush,
    pub border: ID2D1SolidColorBrush,
    pub raised: ID2D1SolidColorBrush,
    pub composer: ID2D1SolidColorBrush,
    pub hover: ID2D1SolidColorBrush,
    pub terracotta: ID2D1SolidColorBrush,
    pub selected: ID2D1SolidColorBrush,
    /// View original's highlighted message, as in egui.
    pub focused: ID2D1SolidColorBrush,
    pub mention: ID2D1SolidColorBrush,
    /// A quote's, "Replying to" excerpt's or forwarded card's mentions:
    /// two-thirds of `mention`'s wash.
    pub mention_quiet: ID2D1SolidColorBrush,
    pub caper: ID2D1SolidColorBrush,
    pub link: ID2D1SolidColorBrush,
    pub link_bg: ID2D1SolidColorBrush,
    pub link_hover: ID2D1SolidColorBrush,
    pub selection: ID2D1SolidColorBrush,
    pub eggshell: ID2D1SolidColorBrush,
    pub blackout: ID2D1SolidColorBrush,
    /// Label/icon ink on `eggshell` primary actions (`action.onPrimary`).
    pub on_action: ID2D1SolidColorBrush,
    /// Field placeholders: muted text at 65%.
    pub hint: ID2D1SolidColorBrush,
    pub error: ID2D1SolidColorBrush,
    /// Your reaction chips: pressed fill and light terracotta label.
    pub pressed: ID2D1SolidColorBrush,
    pub own: ID2D1SolidColorBrush,
    /// Quote panels: `--surface` with a softened border.
    pub surface: ID2D1SolidColorBrush,
    pub border_soft: ID2D1SolidColorBrush,
    /// A quote panel under the pointer: `raised` washed with 7% text and a
    /// text border at 18%, as web.
    pub quote_wash: ID2D1SolidColorBrush,
    pub quote_edge: ID2D1SolidColorBrush,
    pub terracotta_bright: ID2D1SolidColorBrush,
    /// Row highlight washes and accents (`draw_strip`, `thread`).
    pub edit_wash: ID2D1SolidColorBrush,
    pub edit_rail: ID2D1SolidColorBrush,
    pub pin_wash: ID2D1SolidColorBrush,
    pub pin_gold: ID2D1SolidColorBrush,
    pub reply_wash: ID2D1SolidColorBrush,
    pub mention_wash: ID2D1SolidColorBrush,
    /// A hidden spoiler's text: at opacity 0, which `text::draw` skips.
    pub hidden: ID2D1SolidColorBrush,
}

pub struct Formats {
    pub message: IDWriteTextFormat,
    pub name: IDWriteTextFormat,
    pub time: IDWriteTextFormat,
    pub initials: IDWriteTextFormat,
    pub reaction: IDWriteTextFormat,
    pub channel: IDWriteTextFormat,
    pub section: IDWriteTextFormat,
    pub space: IDWriteTextFormat,
    pub header: IDWriteTextFormat,
    pub member: IDWriteTextFormat,
    pub rail: IDWriteTextFormat,
    pub composer: IDWriteTextFormat,
    pub toolbar: IDWriteTextFormat,
    /// Sign-in: the 40px Black heading, 16px body and field text, 14px
    /// labels and notes, the 16px Medium action, 13.6px links, 13px errors.
    pub title: IDWriteTextFormat,
    pub body: IDWriteTextFormat,
    pub field: IDWriteTextFormat,
    pub label: IDWriteTextFormat,
    pub note: IDWriteTextFormat,
    pub action: IDWriteTextFormat,
    pub link_small: IDWriteTextFormat,
    pub error: IDWriteTextFormat,
    /// The who-reacted card's summary.
    pub card: IDWriteTextFormat,
    /// The rail's mention count.
    pub badge: IDWriteTextFormat,
    /// A grouped row's "(edited)" marker.
    pub edited: IDWriteTextFormat,
    /// A reply's quote panel: its text (at most three lines, then an
    /// ellipsis), a deleted original's notice, the author, the small
    /// muted labels and the avatar initials.
    pub quote: IDWriteTextFormat,
    pub quote_deleted: IDWriteTextFormat,
    pub quote_name: IDWriteTextFormat,
    pub quote_meta: IDWriteTextFormat,
    pub quote_initials: IDWriteTextFormat,
    /// A thread root's "N replies" and "View thread".
    pub thread_count: IDWriteTextFormat,
    pub thread_view: IDWriteTextFormat,
    /// The ADMIN badge after a feedback team member's name.
    pub admin_badge: IDWriteTextFormat,
    /// Dialogs: the title, the edit dialog's note and button labels.
    pub dialog_title: IDWriteTextFormat,
    pub dialog_note: IDWriteTextFormat,
    pub button: IDWriteTextFormat,
    /// The reaction picker's labels: egui's 12.5px body text.
    pub picker: IDWriteTextFormat,
    /// The message menu: its 12.48px bold heading and its items.
    pub menu_title: IDWriteTextFormat,
    pub menu_item: IDWriteTextFormat,
    /// The history's head: its 11.52px label and bold button.
    pub head: IDWriteTextFormat,
    pub head_button: IDWriteTextFormat,
    /// "You're viewing older messages": its 13px semibold label, which
    /// wraps when narrow, and its bold button.
    pub toast: IDWriteTextFormat,
    pub toast_button: IDWriteTextFormat,
    /// Message history's compared text: 12px Paper Mono.
    pub mono: IDWriteTextFormat,
    /// An attachment card's name and its detail line (one line each).
    pub file_name: IDWriteTextFormat,
    pub file_detail: IDWriteTextFormat,
    /// A staged file's labelled corner pill (12, semibold).
    pub tile_pill: IDWriteTextFormat,
    /// A link preview's site line and footer, author, title and text, as
    /// egui sizes them (11.5, bold 13, bold 14.4, 13.6).
    pub embed_meta: IDWriteTextFormat,
    pub embed_author: IDWriteTextFormat,
    pub embed_title: IDWriteTextFormat,
    pub embed_text: IDWriteTextFormat,
    /// The GIF picker's tabs (13).
    pub gif_tab: IDWriteTextFormat,
    /// A DM row's name (egui's 13, bold while unread), its "you" or
    /// status note (12) and its small avatar's initials.
    pub direct_name: IDWriteTextFormat,
    pub direct_unread: IDWriteTextFormat,
    pub direct_note: IDWriteTextFormat,
    /// A tooltip's label (14, semibold).
    pub tip: IDWriteTextFormat,
    pub direct_initials: IDWriteTextFormat,
    /// Live dictation's words so far (14, italic).
    pub dictation: IDWriteTextFormat,
}

pub struct Gfx {
    pub d2d: ID2D1Device,
    dxgi: IDXGIDevice3,
    pub dc: ID2D1DeviceContext,
    pub dcomp: IDCompositionDesktopDevice,
    pub dwrite: IDWriteFactory5,
    pub fonts: IDWriteFontCollection1,
    pub wic: IWICImagingFactory,
    pub brushes: Brushes,
    pub formats: Formats,
    pub copy_label: (IDWriteTextLayout, f32, f32),
    solids: std::cell::RefCell<std::collections::HashMap<u32, ID2D1SolidColorBrush>>,
    solids_alpha: std::cell::RefCell<std::collections::HashMap<(u32, u8), ID2D1SolidColorBrush>>,
}

/// Figtree (UI/chat), Nunito (display) and Paper Mono (code), the app fonts
/// (see shared/fonts/README.md).
const APP_FONTS: [&[u8]; 9] = [
    include_bytes!("../../../../shared/fonts/Figtree-Regular.ttf"),
    include_bytes!("../../../../shared/fonts/Figtree-Medium.ttf"),
    include_bytes!("../../../../shared/fonts/Figtree-Bold.ttf"),
    include_bytes!("../../../../shared/fonts/Figtree-Black.ttf"),
    include_bytes!("../../../../shared/fonts/Nunito-Bold.ttf"),
    include_bytes!("../../../../shared/fonts/Nunito-ExtraBold.ttf"),
    include_bytes!("../../../../shared/fonts/PaperMono-Regular.ttf"),
    include_bytes!("../../../../shared/fonts/PaperMono-Medium.ttf"),
    include_bytes!("../../../../shared/fonts/PaperMono-Bold.ttf"),
];

/// The web app's wordmark, drawn with Direct2D's SVG renderer.
const WORDMARK: &[u8] = include_bytes!("../../../web/public/caper-wordmark.svg");

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                // Only Direct2D and DirectComposition use the device, from
                // the UI thread, so the driver's worker threads only add
                // hand-off cost: without them a scrolled frame takes ~40%
                // less CPU, with a dozen fewer threads and ~5 MB less memory.
                D3D11_CREATE_DEVICE_BGRA_SUPPORT
                    | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                Some(&[
                    D3D_FEATURE_LEVEL_11_1,
                    D3D_FEATURE_LEVEL_11_0,
                    D3D_FEATURE_LEVEL_10_1,
                ]),
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            let d3d: ID3D11Device = d3d.ok_or_else(|| Error::from(E_FAIL))?;
            let dxgi: IDXGIDevice3 = d3d.cast()?;
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = factory.CreateDevice(&dxgi)?;
            let dc = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let dcomp: IDCompositionDesktopDevice = DCompositionCreateDevice2(&d2d)?;
            let dwrite: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = dwrite.CreateInMemoryFontFileLoader()?;
            dwrite.RegisterFontFileLoader(&loader)?;
            let builder = dwrite.CreateFontSetBuilder()?;
            for data in APP_FONTS {
                let file = loader.CreateInMemoryFontFileReference(
                    &dwrite,
                    data.as_ptr().cast(),
                    data.len() as u32,
                    None,
                )?;
                builder.AddFontFile(&file)?;
            }
            let fonts = dwrite.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let p = theme::palette();
            let brush = |c: u32, a: f32| dc.CreateSolidColorBrush(&color(c, a), None);
            let brushes = Brushes {
                text: brush(p.text, 1.0)?,
                muted: brush(p.text_muted, 1.0)?,
                border: brush(p.border, 1.0)?,
                raised: brush(p.surface_raised, 1.0)?,
                composer: brush(p.surface_composer, 1.0)?,
                hover: brush(p.hover.0, p.hover.1)?,
                terracotta: brush(p.terracotta, 1.0)?,
                selected: brush(p.terracotta, 0.3)?,
                focused: brush(p.terracotta, 35.0 / 255.0)?,
                mention: brush(p.terracotta, 0.24)?,
                mention_quiet: brush(p.terracotta, 0.16)?,
                caper: brush(p.caper, 1.0)?,
                link: brush(p.link, 1.0)?,
                link_bg: brush(p.link, 0.1)?,
                link_hover: brush(p.link_hover, 1.0)?,
                selection: brush(theme::SELECTION.0, theme::SELECTION.1)?,
                eggshell: brush(p.action, 1.0)?,
                blackout: brush(p.blackout, 1.0)?,
                on_action: brush(p.on_action, 1.0)?,
                hint: brush(p.text_muted, 0.65)?,
                error: brush(p.error, 1.0)?,
                pressed: brush(p.accent_surface, 1.0)?,
                own: brush(p.accent_soft_text, 1.0)?,
                surface: brush(p.surface, 1.0)?,
                border_soft: brush(p.border, 0.7)?,
                quote_wash: brush(p.text, 0.07)?,
                quote_edge: brush(p.text, 0.18)?,
                terracotta_bright: brush(p.terracotta_bright, 1.0)?,
                edit_wash: brush(p.terracotta_bright, 0.13)?,
                edit_rail: brush(p.terracotta_bright, 0.35)?,
                pin_wash: brush(p.pin_wash.0, p.pin_wash.1)?,
                pin_gold: brush(p.pin_gold, 1.0)?,
                reply_wash: brush(p.terracotta, 0.12)?,
                mention_wash: brush(p.terracotta, 0.08)?,
                hidden: {
                    let b = brush(p.text, 1.0)?;
                    b.SetOpacity(0.0);
                    b
                },
            };
            let fmt = |size: f32, weight: DWRITE_FONT_WEIGHT| {
                dwrite.CreateTextFormat(
                    w!("Figtree"),
                    &fonts,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
            };
            let display_fmt = |size: f32, weight: DWRITE_FONT_WEIGHT| {
                dwrite.CreateTextFormat(
                    w!("Nunito"),
                    &fonts,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
            };
            let centered = |size: f32, weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat> {
                let f = fmt(size, weight)?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(f)
            };
            let formats = Formats {
                message: fmt(15.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                name: fmt(15.0, DWRITE_FONT_WEIGHT_BOLD)?,
                time: fmt(11.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                initials: centered(13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                reaction: fmt(12.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                channel: fmt(15.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                section: fmt(13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                space: display_fmt(17.0, DWRITE_FONT_WEIGHT_BOLD)?,
                header: display_fmt(16.0, DWRITE_FONT_WEIGHT_BOLD)?,
                member: fmt(14.0, DWRITE_FONT_WEIGHT_BOLD)?,
                rail: centered(13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                composer: fmt(15.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                toolbar: centered(14.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                title: display_fmt(40.0, DWRITE_FONT_WEIGHT_EXTRA_BOLD)?,
                body: fmt(16.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                field: fmt(16.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                label: fmt(14.0, DWRITE_FONT_WEIGHT_BOLD)?,
                note: fmt(14.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                action: fmt(16.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                link_small: fmt(13.6, DWRITE_FONT_WEIGHT_NORMAL)?,
                error: fmt(13.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                card: fmt(13.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                badge: centered(11.0, DWRITE_FONT_WEIGHT_BOLD)?,
                edited: fmt(10.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                quote: fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                quote_deleted: dwrite.CreateTextFormat(
                    w!("Figtree"),
                    &fonts,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_ITALIC,
                    DWRITE_FONT_STRETCH_NORMAL,
                    12.0,
                    w!("en-us"),
                )?,
                quote_name: fmt(12.0, DWRITE_FONT_WEIGHT_BOLD)?,
                quote_meta: fmt(11.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                quote_initials: centered(7.0, DWRITE_FONT_WEIGHT_BOLD)?,
                thread_count: fmt(12.0, DWRITE_FONT_WEIGHT_BOLD)?,
                thread_view: fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                admin_badge: fmt(9.0, DWRITE_FONT_WEIGHT_BOLD)?,
                dialog_title: display_fmt(18.4, DWRITE_FONT_WEIGHT_BOLD)?,
                dialog_note: fmt(12.8, DWRITE_FONT_WEIGHT_NORMAL)?,
                button: fmt(12.0, DWRITE_FONT_WEIGHT_BOLD)?,
                picker: fmt(12.5, DWRITE_FONT_WEIGHT_NORMAL)?,
                menu_title: fmt(12.48, DWRITE_FONT_WEIGHT_BOLD)?,
                menu_item: fmt(12.48, DWRITE_FONT_WEIGHT_NORMAL)?,
                head: fmt(11.52, DWRITE_FONT_WEIGHT_NORMAL)?,
                head_button: fmt(11.52, DWRITE_FONT_WEIGHT_BOLD)?,
                toast: fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                toast_button: fmt(13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                mono: dwrite.CreateTextFormat(
                    w!("Paper Mono"),
                    &fonts,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    12.0,
                    w!("en-us"),
                )?,
                file_name: fmt(13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                file_detail: fmt(11.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                tile_pill: fmt(12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                embed_meta: fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL)?,
                embed_author: fmt(13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                embed_title: fmt(14.4, DWRITE_FONT_WEIGHT_BOLD)?,
                embed_text: fmt(13.6, DWRITE_FONT_WEIGHT_NORMAL)?,
                gif_tab: fmt(13.0, DWRITE_FONT_WEIGHT_NORMAL)?,
                direct_name: fmt(13.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                direct_unread: fmt(13.0, DWRITE_FONT_WEIGHT_BOLD)?,
                direct_note: fmt(12.0, DWRITE_FONT_WEIGHT_MEDIUM)?,
                tip: fmt(14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                direct_initials: fmt(8.5, DWRITE_FONT_WEIGHT_BOLD)?,
                dictation: dwrite.CreateTextFormat(
                    w!("Figtree"),
                    &fonts,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_ITALIC,
                    DWRITE_FONT_STRETCH_NORMAL,
                    14.0,
                    w!("en-us"),
                )?,
            };
            let f = &formats;
            for f in [
                &f.field,
                &f.action,
                &f.link_small,
                &f.name,
                &f.time,
                &f.reaction,
                &f.channel,
                &f.section,
                &f.space,
                &f.header,
                &f.member,
                &f.quote_name,
                &f.quote_meta,
                &f.thread_count,
                &f.thread_view,
                &f.admin_badge,
            ] {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            // A card's text stops after eight lines with an ellipsis.
            let sign = dwrite.CreateEllipsisTrimmingSign(&f.embed_text)?;
            f.embed_text.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_WORD,
                    ..Default::default()
                },
                &sign,
            )?;
            for f in [
                &f.file_name,
                &f.file_detail,
                &f.direct_name,
                &f.direct_unread,
            ] {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let sign = dwrite.CreateEllipsisTrimmingSign(f)?;
                f.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &sign,
                )?;
            }
            let sign = dwrite.CreateEllipsisTrimmingSign(&f.quote)?;
            f.quote.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_WORD,
                    ..Default::default()
                },
                &sign,
            )?;
            // egui's line height for body text is 1.35 em; match it so wrapped paragraphs line up.
            for f in [&f.message, &f.composer] {
                f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 15.0 * 1.35, 15.0 * 1.05)?;
            }
            let copy_layout =
                dwrite.CreateTextLayout(&wide("Copy"), &formats.file_detail, 44.0, 100_000.0)?;
            let copy_metrics = metrics(&copy_layout);
            Ok(Self {
                d2d,
                dxgi,
                dc,
                dcomp,
                dwrite,
                fonts,
                wic,
                brushes,
                formats,
                copy_label: (
                    copy_layout,
                    copy_metrics.widthIncludingTrailingWhitespace,
                    copy_metrics.height,
                ),
                solids: Default::default(),
                solids_alpha: Default::default(),
            })
        }
    }

    /// While nothing is shown (minimized or hidden in the tray): Direct2D's
    /// caches and the driver's scratch memory go back to the system; they
    /// are made again as the next frame needs them.
    pub fn trim(&self) {
        unsafe {
            self.d2d.ClearResources(0);
            self.dxgi.Trim();
        }
    }

    /// The wordmark as an SVG document scaled to `w`×`h` DIPs.
    pub fn wordmark(&self, w: f32, h: f32) -> Result<ID2D1SvgDocument> {
        let bytes: std::borrow::Cow<'_, [u8]> = if theme::is_light() {
            std::borrow::Cow::Owned(
                String::from_utf8_lossy(WORDMARK)
                    .replace("#f3f4f5", "#111217")
                    .into_bytes(),
            )
        } else {
            std::borrow::Cow::Borrowed(WORDMARK)
        };
        unsafe {
            let stream = windows::Win32::UI::Shell::SHCreateMemStream(Some(&bytes))
                .ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
            let dc: ID2D1DeviceContext5 = self.dc.cast()?;
            dc.CreateSvgDocument(
                &stream,
                D2D_SIZE_F {
                    width: w,
                    height: h,
                },
            )
        }
    }

    /// Recolors every shared brush in place for the active `theme::palette()`,
    /// so existing DirectWrite layouts holding these brushes update immediately.
    pub fn apply_theme(&self) {
        let p = theme::palette();
        unsafe {
            let set = |b: &ID2D1SolidColorBrush, c: u32, a: f32| {
                b.SetColor(&color(c, a));
            };
            set(&self.brushes.text, p.text, 1.0);
            set(&self.brushes.muted, p.text_muted, 1.0);
            set(&self.brushes.border, p.border, 1.0);
            set(&self.brushes.raised, p.surface_raised, 1.0);
            set(&self.brushes.composer, p.surface_composer, 1.0);
            set(&self.brushes.hover, p.hover.0, p.hover.1);
            set(&self.brushes.terracotta, p.terracotta, 1.0);
            set(&self.brushes.selected, p.terracotta, 0.3);
            set(&self.brushes.focused, p.terracotta, 35.0 / 255.0);
            set(&self.brushes.mention, p.terracotta, 0.24);
            set(&self.brushes.mention_quiet, p.terracotta, 0.16);
            set(&self.brushes.caper, p.caper, 1.0);
            set(&self.brushes.link, p.link, 1.0);
            set(&self.brushes.link_bg, p.link, 0.1);
            set(&self.brushes.link_hover, p.link_hover, 1.0);
            set(
                &self.brushes.selection,
                theme::SELECTION.0,
                theme::SELECTION.1,
            );
            set(&self.brushes.eggshell, p.action, 1.0);
            set(&self.brushes.blackout, p.blackout, 1.0);
            set(&self.brushes.on_action, p.on_action, 1.0);
            set(&self.brushes.hint, p.text_muted, 0.65);
            set(&self.brushes.error, p.error, 1.0);
            set(&self.brushes.pressed, p.accent_surface, 1.0);
            set(&self.brushes.own, p.accent_soft_text, 1.0);
            set(&self.brushes.surface, p.surface, 1.0);
            set(&self.brushes.border_soft, p.border, 0.7);
            set(&self.brushes.quote_wash, p.text, 0.07);
            set(&self.brushes.quote_edge, p.text, 0.18);
            set(&self.brushes.terracotta_bright, p.terracotta_bright, 1.0);
            set(&self.brushes.edit_wash, p.terracotta_bright, 0.13);
            set(&self.brushes.edit_rail, p.terracotta_bright, 0.35);
            set(&self.brushes.pin_wash, p.pin_wash.0, p.pin_wash.1);
            set(&self.brushes.pin_gold, p.pin_gold, 1.0);
            set(&self.brushes.reply_wash, p.terracotta, 0.12);
            set(&self.brushes.mention_wash, p.terracotta, 0.08);
            set(&self.brushes.hidden, p.text, 1.0);
        }
        self.solids.borrow_mut().clear();
        self.solids_alpha.borrow_mut().clear();
    }

    /// An opaque brush of colour c, created once (bounded at 256 colours).
    /// Fails only with the device (a lost GPU), which the frame reports instead
    /// of aborting.
    pub fn solid(&self, c: u32) -> Result<ID2D1SolidColorBrush> {
        const MAX_SOLIDS: usize = 256;
        if let Some(brush) = self.solids.borrow().get(&c) {
            return Ok(brush.clone());
        }
        let brush = unsafe { self.dc.CreateSolidColorBrush(&color(c, 1.0), None)? };
        let mut solids = self.solids.borrow_mut();
        if solids.len() >= MAX_SOLIDS {
            solids.clear();
        }
        solids.insert(c, brush.clone());
        Ok(brush)
    }

    /// A translucent brush of colour `c` at opacity `alpha`.
    pub fn solid_alpha(&self, c: u32, alpha: f32) -> Result<ID2D1SolidColorBrush> {
        const MAX_ALPHA_SOLIDS: usize = 256;
        let quantized = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        let key = (c, quantized);
        if let Some(brush) = self.solids_alpha.borrow().get(&key) {
            return Ok(brush.clone());
        }
        let brush = unsafe {
            self.dc
                .CreateSolidColorBrush(&color(c, f32::from(quantized) / 255.0), None)?
        };
        let mut cache = self.solids_alpha.borrow_mut();
        if cache.len() >= MAX_ALPHA_SOLIDS {
            cache.clear();
        }
        cache.insert(key, brush.clone());
        Ok(brush)
    }

    pub fn layout(
        &self,
        text: &[u16],
        format: &IDWriteTextFormat,
        max_width: f32,
    ) -> Result<IDWriteTextLayout> {
        unsafe {
            self.dwrite
                .CreateTextLayout(text, format, max_width, 100_000.0)
        }
    }

    pub fn surface(&self, w: u32, h: u32) -> Result<IDCompositionSurface> {
        unsafe {
            self.dcomp.CreateSurface(
                w.max(1),
                h.max(1),
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_ALPHA_MODE_PREMULTIPLIED,
            )
        }
    }

    pub fn visual(&self) -> Result<IDCompositionVisual2> {
        unsafe { self.dcomp.CreateVisual() }
    }

    /// Decodes an encoded image (PNG, JPEG, ...) into a premultiplied BGRA bitmap.
    pub fn decode(&self, bytes: &[u8]) -> Result<ID2D1Bitmap1> {
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = self.wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let converter = self.wic.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            self.dc.CreateBitmapFromWicBitmap(&converter, None)
        }
    }

    /// A bitmap from premultiplied BGRA pixels.
    pub fn bitmap(&self, w: u32, h: u32, bgra: &[u8]) -> Result<ID2D1Bitmap1> {
        bitmap_on(&self.dc, w, h, bgra)
    }
}

/// A bitmap on `dc`'s device from premultiplied BGRA pixels.
pub fn bitmap_on(dc: &ID2D1DeviceContext, w: u32, h: u32, bgra: &[u8]) -> Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    unsafe {
        dc.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            Some(bgra.as_ptr().cast()),
            w * 4,
            &props,
        )
    }
}

fn begin(dc: &ID2D1DeviceContext, scale: f32, dx: f32, dy: f32) {
    unsafe {
        dc.SetDpi(96.0, 96.0);
        dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        dc.SetTransform(&Matrix3x2 {
            M11: scale,
            M12: 0.0,
            M21: 0.0,
            M22: scale,
            M31: dx,
            M32: dy,
        });
    }
}

/// Draws a whole composition surface in DIPs (origin at its top-left).
pub fn draw(
    surface: &IDCompositionSurface,
    scale: f32,
    f: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
) -> Result<()> {
    unsafe {
        let mut offset = POINT::default();
        let dc: ID2D1DeviceContext = surface.BeginDraw(None, &mut offset)?;
        begin(&dc, scale, offset.x as f32, offset.y as f32);
        let result = f(&dc);
        surface.EndDraw()?;
        result
    }
}

/// Draws into `r` (physical pixels) of a surface with DIP coordinates whose
/// origin is the top-left of `r`, so huge virtual-surface coordinates never
/// reach Direct2D's float math. Only `r` is updated.
pub fn draw_local<S: Interface>(
    surface: &S,
    r: RECT,
    scale: f32,
    f: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
) -> Result<()> {
    unsafe {
        let s: IDCompositionSurface = surface.cast()?;
        let mut offset = POINT::default();
        let dc: ID2D1DeviceContext = s.BeginDraw(Some(&r), &mut offset)?;
        begin(&dc, scale, offset.x as f32, offset.y as f32);
        dc.PushAxisAlignedClip(
            &rect(
                0.0,
                0.0,
                (r.right - r.left) as f32 / scale,
                (r.bottom - r.top) as f32 / scale,
            ),
            D2D1_ANTIALIAS_MODE_ALIASED,
        );
        let result = f(&dc);
        dc.PopAxisAlignedClip();
        s.EndDraw()?;
        result
    }
}

/// `radius`, at most half `r`'s shorter side, so `RADIUS_PILL` draws a
/// pill (or a circle) at any size.
fn pill_clamp(r: D2D_RECT_F, radius: f32) -> f32 {
    radius
        .min((r.right - r.left).min(r.bottom - r.top) / 2.0)
        .max(0.0)
}

pub fn fill_round(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    radius: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let radius = pill_clamp(r, radius);
    unsafe {
        dc.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            },
            brush,
        )
    }
}

pub fn stroke_round(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    radius: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let r = rect(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5);
    let radius = pill_clamp(r, radius);
    unsafe {
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            },
            brush,
            1.0,
            None,
        )
    }
}

pub fn metrics(layout: &IDWriteTextLayout) -> DWRITE_TEXT_METRICS {
    let mut m = DWRITE_TEXT_METRICS::default();
    unsafe {
        let _ = layout.GetMetrics(&mut m);
    }
    m
}

/// Rectangles covering a UTF-16 range of a layout, relative to the layout origin.
pub fn range_rects(
    layout: &IDWriteTextLayout,
    start: u32,
    len: u32,
) -> Vec<DWRITE_HIT_TEST_METRICS> {
    unsafe {
        let mut n = 0u32;
        let _ = layout.HitTestTextRange(start, len, 0.0, 0.0, None, &mut n);
        let mut out = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
        if n == 0
            || layout
                .HitTestTextRange(start, len, 0.0, 0.0, Some(&mut out), &mut n)
                .is_err()
        {
            return Vec::new();
        }
        out.truncate(n as usize);
        out
    }
}

/// A quote block's bar width and the indent of the text beside it, as
/// web's `.chat-quote` (a 3px border and 12px of padding).
pub const QUOTE_BAR: f32 = 3.0;
pub const QUOTE_INDENT: f32 = 12.0;

/// Indents quoted text (`quotes`: UTF-16 start and length in `text`, the
/// layout's text) by `QUOTE_INDENT`: each line that starts inside a quote,
/// wrapped ones too, gets leading spacing on its first character. Lines
/// are taken top-down, since indenting one rewraps only those after it.
/// Call again after `SetMaxWidth`.
pub fn indent_quotes(
    layout: &IDWriteTextLayout,
    text: &[u16],
    quotes: &[(u32, u32)],
) -> Result<()> {
    let quoted = |p: u32| quotes.iter().any(|&(s, l)| p >= s && p < s + l);
    let spaced: IDWriteTextLayout1 = layout.cast()?;
    let one = |p: u32| DWRITE_TEXT_RANGE {
        startPosition: p,
        length: 1,
    };
    unsafe {
        spaced.SetCharacterSpacing(
            0.0,
            0.0,
            0.0,
            DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: text.len() as u32,
            },
        )?;
    }
    if quotes.is_empty() {
        return Ok(());
    }
    // A quoted line's first character always starts a line.
    let mut indented: Vec<u32> = (0..text.len() as u32)
        .filter(|&p| quoted(p) && (p == 0 || text[p as usize - 1] == '\n' as u16))
        .collect();
    for &p in &indented {
        unsafe { spaced.SetCharacterSpacing(QUOTE_INDENT, 0.0, 0.0, one(p))? };
    }
    // Then each wrapped line inside a quote, the first one still flush.
    for _ in 0..text.len() {
        let mut count = 0u32;
        let mut lines = Vec::new();
        unsafe {
            let _ = layout.GetLineMetrics(None, &mut count);
            lines.resize(count as usize, DWRITE_LINE_METRICS::default());
            layout.GetLineMetrics(Some(&mut lines[..]), &mut count)?;
        }
        let mut start = 0u32;
        let mut next = None;
        for line in &lines[..(count as usize).min(lines.len())] {
            if quoted(start) && !indented.contains(&start) {
                next = Some(start);
                break;
            }
            start += line.length;
        }
        let Some(p) = next else { break };
        unsafe { spaced.SetCharacterSpacing(QUOTE_INDENT, 0.0, 0.0, one(p))? };
        indented.push(p);
    }
    Ok(())
}

/// Adds the UTF-16 range `start..start + len` to `out`, joined to the last
/// range when it follows on: a spoiler with a bold word is one spoiler, and
/// consecutive quoted lines are one block.
pub fn join_range(out: &mut Vec<(u32, u32)>, start: usize, len: usize) {
    let (start, len) = (start as u32, len as u32);
    if let Some(last) = out.last_mut().filter(|last| last.0 + last.1 == start) {
        last.1 += len;
    } else {
        out.push((start, len));
    }
}

/// The top and bottom of the lines `start..start + len` of `layout` covers
/// (a quote block's bar), relative to the layout origin.
pub fn range_extent(layout: &IDWriteTextLayout, start: u32, len: u32) -> Option<(f32, f32)> {
    range_rects(layout, start, len)
        .iter()
        .map(|m| (m.top, m.top + m.height))
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
}

/// The UTF-16 ranges of `text`'s resolved mentions, highlighted quietly
/// in reply quotes and the "Replying to" excerpt.
pub fn mention_ranges(text: &str, mentions: &[caper_client::model::Mention]) -> Vec<(u32, u32)> {
    let utf16 = |end: usize| text[..end].encode_utf16().count() as u32;
    caper_client::mentions::highlights(text, mentions)
        .into_iter()
        .map(|(range, _)| {
            let start = utf16(range.start);
            (start, utf16(range.end) - start)
        })
        .collect()
}

/// Quiet mention washes behind `layout` drawn at (`x`, `y`), on the lines
/// it shows (a trimmed layout's hidden lines get none).
pub fn fill_quiet_mentions(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    layout: &IDWriteTextLayout,
    ranges: &[(u32, u32)],
    x: f32,
    y: f32,
) {
    let shown = unsafe { layout.GetMaxHeight() };
    for &(s, l) in ranges {
        for h in range_rects(layout, s, l) {
            if h.top + h.height > shown + 0.5 {
                continue;
            }
            fill_round(
                dc,
                rect(
                    x + h.left - 2.0,
                    y + h.top,
                    x + h.left + h.width + 2.0,
                    y + h.top + h.height,
                ),
                4.0,
                &g.brushes.mention_quiet,
            );
        }
    }
}

/// UTF-16 position under a point relative to the layout origin.
/// Whether (`x`, `y`) is on `layout`'s text, not just in its box.
pub fn on_text(layout: &IDWriteTextLayout, x: f32, y: f32) -> bool {
    let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        let _ = layout.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m);
    }
    inside.as_bool()
}

pub fn hit_point(layout: &IDWriteTextLayout, x: f32, y: f32) -> u32 {
    let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        let _ = layout.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m);
    }
    m.textPosition + if trailing.as_bool() { m.length } else { 0 }
}

/// Combines `on_text` and `hit_point` into a single DirectWrite `HitTestPoint` call.
pub fn hit_text_point(layout: &IDWriteTextLayout, x: f32, y: f32) -> Option<u32> {
    let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        let _ = layout.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m);
    }
    inside
        .as_bool()
        .then_some(m.textPosition + if trailing.as_bool() { m.length } else { 0 })
}
