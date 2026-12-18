//! The egui client's Lucide icons (`apps/native/desktop/resources/icons`),
//! drawn as vectors with Direct2D's SVG renderer. Each icon and colour pair
//! is parsed once into an SVG document and reused.
use crate::icon_motion::Pose;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::*;
use windows_numerics::Matrix3x2;

macro_rules! icons {
    ($($name:ident => $file:literal,)* ; $($inline:ident => $svg:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Icon { $($name,)* $($inline,)* }

        impl Icon {
            fn source(self) -> &'static str {
                match self {
                    $(Self::$name => include_str!(concat!("../../desktop/resources/icons/", $file)),)*
                    $(Self::$inline => $svg,)*
                }
            }
        }
    };
}

icons! {
    ArrowRight => "arrow-right.svg",
    AudioLines => "audio-lines.svg",
    Ban => "ban.svg",
    Bell => "bell.svg",
    BellOff => "bell-off.svg",
    BellRing => "bell-ring.svg",
    Check => "check.svg",
    ChevronDown => "chevron-down.svg",
    ChevronLeft => "chevron-left.svg",
    ChevronRight => "chevron-right.svg",
    Close => "x.svg",
    ScreenShare => "screen-share.svg",
    ScreenShareOff => "screen-share-off.svg",
    Copy => "copy.svg",
    Download => "download.svg",
    Eye => "eye.svg",
    ExternalLink => "external-link.svg",
    EyeOff => "eye-off.svg",
    FileText => "file-text.svg",
    Flag => "flag.svg",
    Forward => "forward.svg",
    Gif => "gif.svg",
    Hash => "hash.svg",
    Headphones => "headphones.svg",
    History => "history.svg",
    Images => "images.svg",
    Lightbulb => "lightbulb.svg",
    Link => "link.svg",
    Lock => "lock.svg",
    LogOut => "log-out.svg",
    MessageCircle => "message-circle.svg",
    Menu => "menu.svg",
    Mic => "mic.svg",
    MicOff => "mic-off.svg",
    More => "ellipsis.svg",
    PawPrint => "paw-print.svg",
    Pencil => "pencil.svg",
    PhoneOff => "phone-off.svg",
    Pin => "pin.svg",
    PinOff => "pin-off.svg",
    Plane => "plane.svg",
    Pause => "pause.svg",
    Play => "play.svg",
    Plus => "plus.svg",
    Reply => "reply.svg",
    Retry => "rotate-ccw.svg",
    Search => "search.svg",
    Send => "send.svg",
    Settings => "settings.svg",
    Smile => "smile.svg",
    SmilePlus => "smile-plus.svg",
    Thread => "thread.svg",
    Trash => "trash-2.svg",
    Trophy => "trophy.svg",
    Users => "users.svg",
    Utensils => "utensils.svg",
    Volume => "volume-2.svg",
    VolumeX => "volume-x.svg",
    ;
    // Lucide's phone, for calls in DMs.
    Phone => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z"/></svg>"##,
    // The formatting toolbar's icons, as web's: Lucide, and the shared
    // Strikethrough (`shared/message-icons.ts`).
    Bold => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 12h9a4 4 0 0 1 0 8H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h7a4 4 0 0 1 0 8"/></svg>"##,
    Italic => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="19" x2="10" y1="4" y2="4"/><line x1="14" x2="5" y1="20" y2="20"/><line x1="15" x2="9" y1="4" y2="20"/></svg>"##,
    Underline => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4v6a6 6 0 0 0 12 0V4"/><line x1="4" x2="20" y1="20" y2="20"/></svg>"##,
    Strikethrough => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 5.5C15.2 4.5 13.7 4 12 4c-2.6 0-4.5 1.4-4.5 3.4 0 1.4.8 2.4 2.4 3"/><path d="M14.5 13.5c1.5.7 2.2 1.7 2.2 3.1 0 2.1-2 3.4-4.7 3.4-2 0-3.7-.7-4.6-1.8"/><line x1="3" x2="21" y1="12" y2="12" stroke-width="2.2"/></svg>"##,
    Code => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>"##,
    CodeBlock => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 9.5 8 12l2 2.5"/><path d="m14 9.5 2 2.5-2 2.5"/><rect width="18" height="18" x="3" y="3" rx="2"/></svg>"##,
    // `shared/reply-socket.svg`, in a square viewBox: the reply string's
    // ends. Its mouth sits at (12, 8) of the 16-unit square.
    ReplySocket => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="-14 -8 16 16" fill="none"><defs><linearGradient id="metal" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#646b70"/><stop offset=".32" stop-color="#a2a9ad"/><stop offset=".55" stop-color="#70787d"/><stop offset="1" stop-color="#30363a"/></linearGradient></defs><path d="M-12 -2.4Q-13 0 -12 2.4L-1 4.5V-4.5Z" fill="url(#metal)" stroke="#34383b" stroke-width=".6"/><path d="M-11 -1.6L-3 -3" stroke="#c3c8cb" stroke-opacity=".35" stroke-width=".6" stroke-linecap="round"/><ellipse cx="-1" rx="1.6" ry="4.5" fill="#252a2d" stroke="#b64d32" stroke-width=".8"/><ellipse cx="-1" rx=".7" ry="3.4" fill="#151719"/></svg>"##,
    // Lucide's clock, for Schedule message.
    Clock => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/></svg>"##,
    // Do Not Disturb's badge and menu icon (Lucide `moon`).
    Moon => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>"##,
    // Feedback tile in the rail footer (Lucide `life-buoy`).
    LifeBuoy => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="m4.93 4.93 4.24 4.24"/><path d="m14.83 9.17 4.24-4.24"/><path d="m14.83 14.83 4.24 4.24"/><path d="m9.17 14.83-4.24 4.24"/><circle cx="12" cy="12" r="4"/></svg>"##,
    // Open in viewer, as web's inline video (Lucide `maximize-2`).
    Maximize => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" x2="14" y1="3" y2="10"/><line x1="3" x2="10" y1="21" y2="14"/></svg>"##,
    // Leave full screen in the screen-share viewer (Lucide `minimize-2`).
    Minimize => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 14 10 14 10 20"/><polyline points="20 10 14 10 14 4"/><line x1="14" x2="21" y1="10" y2="3"/><line x1="3" x2="10" y1="21" y2="14"/></svg>"##,
    // Create category, as web's (Lucide `folder-plus`).
    FolderPlus => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 10v6"/><path d="M9 13h6"/><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/></svg>"##,
    // Lucide's badge-check, marking the official Caper space.
    BadgeCheck => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.85 8.62a4 4 0 0 1 4.78-4.77 4 4 0 0 1 6.74 0 4 4 0 0 1 4.78 4.78 4 4 0 0 1 0 6.74 4 4 0 0 1-4.77 4.78 4 4 0 0 1-6.75 0 4 4 0 0 1-4.78-4.77 4 4 0 0 1 0-6.76Z"/><path d="m9 12 2 2 4-4"/></svg>"##,
    // Lucide's user-plus, beside "joined the space." lines.
    UserPlus => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><line x1="19" x2="19" y1="8" y2="14"/><line x1="22" x2="16" y1="11" y2="11"/></svg>"##,
    TextQuote => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17 6H3"/><path d="M21 12H8"/><path d="M21 18H8"/><path d="M3 12v6"/></svg>"##,
    // Slightly thicker corner-up-left reply arrow for the composer reply card.
    ReplyBold => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 14 4 9 9 4"/><path d="M20 20v-7a4 4 0 0 0-4-4H4"/></svg>"##,
    // Lucide arrow-up for inline dictation / voice-note send button.
    ArrowUp => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 7-7 7 7"/><path d="M12 19V5"/></svg>"##,
    // Filled stop square for inline dictation and voice-note stop buttons.
    Square => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#ffffff" stroke="none"><rect width="12" height="12" x="6" y="6" rx="2.5"/></svg>"##,
    // Filled play triangle for audio check playback controls.
    PlayFilled => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#ffffff" stroke="none"><polygon points="6 4 20 12 6 20 6 4"/></svg>"##,
    // Lucide icons for Settings sidebar categories and Profile menu.
    User => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>"##,
    Palette => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="13.5" cy="6.5" r=".5" fill="#ffffff"/><circle cx="17.5" cy="10.5" r=".5" fill="#ffffff"/><circle cx="8.5" cy="7.5" r=".5" fill="#ffffff"/><circle cx="6.5" cy="12.5" r=".5" fill="#ffffff"/><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z"/></svg>"##,
    Shield => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/></svg>"##,
    Monitor => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="20" height="14" x="2" y="3" rx="2"/><line x1="8" x2="16" y1="21" y2="21"/><line x1="12" x2="12" y1="17" y2="21"/></svg>"##,
    Info => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>"##,
    // Lucide globe & sliders-horizontal for the Search scope menu and Filters button.
    Globe => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/></svg>"##,
    SlidersHorizontal => r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/></svg>"##,
}

thread_local! {
    static DOCS: RefCell<HashMap<(Icon, u32), ID2D1SvgDocument>> = RefCell::new(HashMap::new());
}

/// The 24-unit icon recoloured to `color` (0xRRGGBB, with `alpha`).
fn document(
    dc: &ID2D1DeviceContext5,
    icon: Icon,
    color: u32,
    alpha: f32,
) -> Result<ID2D1SvgDocument> {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    let key = (icon, color << 8 | a);
    if let Some(d) = DOCS.with(|d| d.borrow().get(&key).cloned()) {
        return Ok(d);
    }
    let source = icon
        .source()
        .replace(
            "stroke=\"#ffffff\"",
            &format!("stroke=\"#{color:06x}\" stroke-opacity=\"{alpha}\""),
        )
        .replace(
            "fill=\"#ffffff\"",
            &format!("fill=\"#{color:06x}\" fill-opacity=\"{alpha}\""),
        );
    let doc = unsafe {
        let stream = windows::Win32::UI::Shell::SHCreateMemStream(Some(source.as_bytes()))
            .ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
        dc.CreateSvgDocument(
            &stream,
            D2D_SIZE_F {
                width: 24.0,
                height: 24.0,
            },
        )?
    };
    DOCS.with(|d| {
        let mut d = d.borrow_mut();
        if d.len() >= 256 {
            d.clear();
        }
        d.insert(key, doc.clone());
    });
    Ok(doc)
}

/// Draws `icon` filling the square `r` (DIPs, in the context's current
/// transform) in colour `color` at opacity `alpha`.
pub fn draw(dc: &ID2D1DeviceContext, icon: Icon, r: D2D_RECT_F, color: u32, alpha: f32) {
    draw_posed(dc, icon, r, color, alpha, Pose::default(), 0.5);
}

/// `draw`, with the glyph grown about its centre, turned about the point
/// `pivot_y` down its middle and moved (`icon_motion`).
pub fn draw_posed(
    dc: &ID2D1DeviceContext,
    icon: Icon,
    r: D2D_RECT_F,
    color: u32,
    alpha: f32,
    pose: Pose,
    pivot_y: f32,
) {
    let Ok(dc5) = dc.cast::<ID2D1DeviceContext5>() else {
        return;
    };
    let Ok(doc) = document(&dc5, icon, color, alpha) else {
        return;
    };
    unsafe {
        let mut old = Matrix3x2::default();
        dc.GetTransform(&mut old);
        let k = (r.right - r.left) / 24.0;
        let local = Matrix3x2 {
            M11: k,
            M12: 0.0,
            M21: 0.0,
            M22: k,
            M31: r.left,
            M32: r.top,
        };
        dc.SetTransform(&(local * posed(r, pose, pivot_y) * old));
        dc5.DrawSvgDocument(&doc);
        dc.SetTransform(&old);
    }
}

/// The pose as a transform of the icon's square `r`: grown about its
/// centre, turned about (centre, `pivot_y` down) and moved.
fn posed(r: D2D_RECT_F, pose: Pose, pivot_y: f32) -> Matrix3x2 {
    if pose == Pose::default() {
        return Matrix3x2::identity();
    }
    let cx = (r.left + r.right) / 2.0;
    let k = 1.0 + pose.grow;
    let grow = Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: cx - k * cx,
        M32: (r.top + r.bottom) / 2.0 * (1.0 - k),
    };
    let py = r.top + (r.bottom - r.top) * pivot_y;
    let (sin, cos) = pose.turn.to_radians().sin_cos();
    let turn = Matrix3x2 {
        M11: cos,
        M12: sin,
        M21: -sin,
        M22: cos,
        M31: cx - cos * cx + sin * py,
        M32: py - sin * cx - cos * py,
    };
    grow * turn * Matrix3x2::translation(pose.dx, pose.dy)
}
