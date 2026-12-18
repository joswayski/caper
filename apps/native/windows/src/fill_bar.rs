//! The Fill bar: Caper's volume control for input, output and per-person
//! volume. The whole rounded bar is the control: press or drag anywhere to
//! set 0–200 %, with the label on the left and the percent on the right
//! inside it, a mark at 100 %, and the prismatic voice palette revealed from
//! the left up to the value. Its value math lives in `value`; the call card
//! and Settings own the input and UI Automation around it.
pub mod value;

use crate::gfx::{self, Gfx, rect};
use crate::overlay::Rect;
use crate::text;
use crate::theme::RADIUS_ITEM;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::*;
use windows_numerics::Vector2;

/// A bar's height on desktop.
pub const HEIGHT: f32 = 24.0;
/// Room between the bar's edges and its label and percent.
const PAD: f32 = 8.0;
/// The prismatic voice palette (`apps/web/src/chat/strata.ts`), spanning the
/// whole bar whatever its value.
const STOPS: [(f32, u32); 5] = [
    (0.0, 0xA780F2),
    (0.28, 0x68AFEC),
    (0.52, 0x63D2C1),
    (0.76, 0xD7CD82),
    (1.0, 0xE58BB7),
];

/// `borders.subtle` for the current appearance.
fn subtle_border() -> (u32, f32) {
    if crate::theme::is_light() {
        (0x0F172A, 0.05)
    } else {
        (0xFFFFFF, 0.05)
    }
}

/// Lines up a layout's digits so a changing percent or timer doesn't jitter.
pub fn tabular(g: &Gfx, layout: &IDWriteTextLayout, len: usize) {
    unsafe {
        if let Ok(typography) = g.dwrite.CreateTypography() {
            let _ = typography.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            });
            let _ = layout.SetTypography(
                &typography,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: len as u32,
                },
            );
        }
    }
}

/// Draws a bar at `r` (in `dc`'s coordinates) showing `value` out of 200.
/// `active` is a drag or keyboard focus; a disabled bar draws at half
/// opacity. Focus rings are the caller's, as for its other controls.
pub fn draw(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    (x, y, w, h): Rect,
    label: &str,
    value: u16,
    hover: bool,
    active: bool,
    enabled: bool,
) -> Result<()> {
    let dim = if enabled { 1.0 } else { 0.5 };
    let bar = rect(x, y, x + w, y + h);
    let round = D2D1_ROUNDED_RECT {
        rect: bar,
        radiusX: RADIUS_ITEM.min(h / 2.0),
        radiusY: RADIUS_ITEM.min(h / 2.0),
    };
    unsafe {
        dc.FillRoundedRectangle(
            &round,
            &g.solid_alpha(crate::theme::surface_composer(), dim)?,
        );
    }
    // The palette spans the whole bar and is clipped, never stretched, to
    // the value.
    let fill = value::fill_w(value, w);
    if fill > 0.0 {
        let stops = STOPS.map(|(position, c)| D2D1_GRADIENT_STOP {
            position,
            color: gfx::color(c, 1.0),
        });
        unsafe {
            let collection = ID2D1RenderTarget::CreateGradientStopCollection(
                dc,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: x, Y: y },
                    endPoint: Vector2 { X: x + w, Y: y },
                },
                None,
                &collection,
            )?;
            brush.SetOpacity(value::alpha(hover && enabled, active && enabled) * dim);
            dc.PushAxisAlignedClip(
                &rect(x, y, x + fill, y + h),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            dc.FillRoundedRectangle(&round, &brush);
            dc.PopAxisAlignedClip();
        }
    }
    let (border, border_alpha) = subtle_border();
    gfx::stroke_round(
        dc,
        bar,
        RADIUS_ITEM,
        &g.solid_alpha(border, border_alpha * dim)?,
    );
    // The 100 % mark, inset 6 top and bottom.
    let mid = (x + w / 2.0).round();
    unsafe {
        dc.FillRectangle(
            &rect(mid - 0.5, y + 6.0, mid + 0.5, y + h - 6.0),
            &g.solid_alpha(crate::theme::text(), 0.32 * dim)?,
        );
    }
    let ink = g.solid_alpha(crate::theme::text(), dim)?;
    let shown = value::percent(value);
    let pct = g.layout(&gfx::wide(&shown), &g.formats.direct_note, w.max(1.0))?;
    tabular(g, &pct, shown.encode_utf16().count());
    let pm = gfx::metrics(&pct);
    let pct_w = pm.widthIncludingTrailingWhitespace;
    text::draw(
        dc,
        &pct,
        x + w - PAD - pct_w,
        y + (h - pm.height) / 2.0,
        &ink,
    );
    let room = (w - 2.0 * PAD - pct_w - 6.0).max(0.0);
    if room >= 12.0 {
        let l = g.layout(&gfx::wide(label), &g.formats.direct_note, room)?;
        unsafe {
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let ellipsis = g
                .dwrite
                .CreateEllipsisTrimmingSign(&g.formats.direct_note)?;
            l.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                },
                &ellipsis,
            )?;
            dc.PushAxisAlignedClip(
                &rect(x + PAD, y, x + PAD + room, y + h),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
        }
        let lm = gfx::metrics(&l);
        text::draw(dc, &l, x + PAD, y + (h - lm.height) / 2.0, &ink);
        unsafe {
            dc.PopAxisAlignedClip();
        }
    }
    Ok(())
}
