//! Files attached in the composer, as in the egui client: picked with the
//! system dialog (Attach files), dropped on the window or pasted, each
//! uploading at once and shown as a 104-point tile above the text with
//! Remove in its top-right corner, a Spoiler pill bottom-left, a centred
//! progress ring over a dimmed tile while it is busy and, after a failure,
//! Retry. The upload state is the shared `caper_client::drafts::Upload`;
//! sending waits for every file.
use crate::composer::{self, PAD};
use crate::files::{D2d, alpha, cover, line};
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::live::Sent;
use crate::theme::*;
use crate::{App, overlay};
use caper_client::Rgba;
use caper_client::drafts::{self, Progress, Upload};
use caper_client::media::Textures;
use caper_client::model::AttachmentKind;
use caper_client::uploads::Scratch;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};
use windows::core::*;

/// A staged file's tile, as in egui.
pub const TILE: f32 = 104.0;
const GAP: f32 = 8.0;
/// The text's room after the Attach files button.
pub const ATTACH_W: f32 = 30.0;
/// The text's room before the GIF button, while GIFs are available.
pub const GIF_W: f32 = 36.0;
/// The text's room before Insert emoji, between GIF and Dictate.
pub const EMOJI_W: f32 = 36.0;
/// The text's room before Dictate, the line's last button.
pub const MIC_W: f32 = 36.0;
/// The text's room before Schedule message, shown while there is
/// something to schedule (`App::schedule_shown`).
pub const SCHEDULE_W: f32 = 36.0;
const NOTICE_H: f32 = 18.0;
/// A staged recording's chip (egui's `voice_chip`).
pub const CHIP_W: f32 = 236.0;
pub const CHIP_H: f32 = 52.0;
/// A corner control's face (Remove's circle, the Spoiler pill's height
/// over two), its inset from the tile's edges and Remove's pointer target.
const CORNER_R: f32 = 12.0;
const CORNER_INSET: f32 = 6.0;
const CORNER_HIT: f32 = 36.0;
/// The Spoiler pill's pointer target, from the tile's bottom-left corner.
const PILL_HIT_W: f32 = 84.0;
/// The busy ring: its diameter and stroke.
const RING: f32 = 28.0;
const RING_STROKE: f32 = 3.0;
/// The controls' constant ink, on their dark face in every theme.
const ON_FACE: u32 = 0xF4F4F6;
/// Releases removed files once their grace ends, and turns busy rings
/// while a file has no fraction to show.
pub const TIMER_DRAFTS: usize = 51;

/// An open native file picker and its target composer (`None` for the channel
/// composer, `Some(root)` for an open thread).
pub struct FileDialog {
    pub thread_root: Option<String>,
    pub rx: Receiver<Vec<PathBuf>>,
}

/// A voice message sends separately, retaining its id across uncertain failures.
pub struct AutoSend {
    pub client_id: String,
    pub chat_token: String,
    pub reply: Option<String>,
    pub sending: bool,
    /// Once attempted, the asset might belong to an accepted message.
    pub attempted: bool,
}

/// A composer file: the shared upload state and its tile's bitmaps.
pub struct Draft {
    pub upload: Upload,
    pub auto_send: Option<AutoSend>,
    /// The sender's own decoded copy, once preparing produced one.
    pub thumb: Option<Rgba>,
    /// A thumbnail arrived since the last upload event was handled.
    pub thumb_changed: bool,
    bitmap: Option<ID2D1Bitmap1>,
    cover: Option<ID2D1Bitmap1>,
}

impl caper_client::drafts::Staged for Draft {
    fn upload(&self) -> &Upload {
        &self.upload
    }
    fn upload_mut(&mut self) -> &mut Upload {
        &mut self.upload
    }
    /// A voice message sending on its own is not part of the draft.
    fn in_composer(&self) -> bool {
        self.auto_send.is_none()
    }
}

impl Draft {
    pub fn new(upload: Upload) -> Self {
        Self {
            upload,
            auto_send: None,
            thumb: None,
            thumb_changed: false,
            bitmap: None,
            cover: None,
        }
    }

    pub fn set_thumbnail(&mut self, image: Rgba) {
        self.thumb = Some(image);
        self.thumb_changed = true;
        self.bitmap = None;
        self.cover = None;
    }

    /// Creates the tile's bitmaps (the picture and its blurred spoiler
    /// cover) once its thumbnail is known.
    pub fn prepare(&mut self, tex: &mut D2d) {
        if self.bitmap.is_none()
            && let Some(image) = &self.thumb
        {
            self.bitmap = tex.create("draft", image);
            self.cover = caper_client::media::blur(image)
                .and_then(|blurred| tex.create("draft-cover", &blurred));
        }
    }
}

/// A control in the composer box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Format(composer::Style),
    Attach,
    /// Send a GIF: opens the picker.
    Gif,
    /// Insert emoji: opens the emoji picker for the draft.
    Emoji,
    /// Schedule message: opens its menu (`crate::schedule`).
    Schedule,
    /// Dictate: records in the composer's place.
    Mic,
    /// The link card's Remove: send without previews.
    RemovePreview,
    /// The open channel's file `k`: its tile (preview), spoiler toggle,
    /// Remove and Retry; a staged recording's chip has Play (or
    /// Pause), Remove and Retry upload.
    Play(usize),
    Open(usize),
    Spoiler(usize),
    Remove(usize),
    Retry(usize),
}

/// Tiles for the files in a box `w` wide (a chip for each staged
/// recording, `voice`), wrapping into rows, and the height they and an
/// optional notice line take above the text (0 for neither, so the box
/// is unchanged without files).
pub fn strip(voice: &[bool], w: f32, notice: bool) -> (Vec<D2D_RECT_F>, f32) {
    let (mut x, mut y, mut row) = (PAD, PAD, 0.0_f32);
    let mut tiles = Vec::with_capacity(voice.len());
    for &chip in voice {
        let (tw, th) = if chip { (CHIP_W, CHIP_H) } else { (TILE, TILE) };
        if x > PAD && x + tw > w - PAD {
            (x, y, row) = (PAD, y + row + GAP, 0.0);
        }
        tiles.push(rect(x, y, x + tw, y + th));
        x += tw + GAP;
        row = row.max(th);
    }
    let mut h = if voice.is_empty() { 0.0 } else { y + row };
    if notice {
        h += if voice.is_empty() { PAD } else { 6.0 } + NOTICE_H;
    }
    (tiles, h)
}

/// Whether tile `t` is a recording's chip rather than a square.
fn is_chip(t: D2D_RECT_F) -> bool {
    t.bottom - t.top < TILE
}

fn chip_play(c: D2D_RECT_F) -> D2D_RECT_F {
    let (cx, cy) = (c.left + 22.0, (c.top + c.bottom) / 2.0);
    rect(cx - 14.0, cy - 14.0, cx + 14.0, cy + 14.0)
}

fn chip_remove(c: D2D_RECT_F) -> D2D_RECT_F {
    let (cx, cy) = (c.right - 18.0, (c.top + c.bottom) / 2.0);
    rect(cx - 12.0, cy - 12.0, cx + 12.0, cy + 12.0)
}

/// The upload's line along the chip's bottom: progress, or Retry upload.
fn chip_status(c: D2D_RECT_F) -> D2D_RECT_F {
    rect(
        chip_play(c).right + 8.0,
        c.bottom - 18.0,
        chip_remove(c).left - 6.0,
        c.bottom - 6.0,
    )
}

/// Attach files, beside the first line of text below the files.
pub fn attach_rect(top: f32) -> D2D_RECT_F {
    let cy = top + PAD + composer::LINE / 2.0;
    rect(8.0, cy - 14.0, 36.0, cy + 14.0)
}

/// Send a GIF, before Insert emoji on the first line in a box `bw` wide.
pub fn gif_rect(top: f32, bw: f32) -> D2D_RECT_F {
    let e = emoji_rect(top, bw);
    rect(e.left - GIF_W, e.top, e.right - EMOJI_W, e.bottom)
}

/// Schedule message, before Send a GIF (or Insert emoji without GIFs).
pub fn schedule_rect(top: f32, bw: f32, gif: bool) -> D2D_RECT_F {
    let before = if gif {
        gif_rect(top, bw)
    } else {
        emoji_rect(top, bw)
    };
    rect(
        before.left - SCHEDULE_W,
        before.top,
        before.right - SCHEDULE_W,
        before.bottom,
    )
}

/// Insert emoji, before Dictate on the first line in a box `bw` wide.
pub fn emoji_rect(top: f32, bw: f32) -> D2D_RECT_F {
    let m = mic_rect(top, bw);
    rect(m.left - EMOJI_W, m.top, m.right - MIC_W, m.bottom)
}

/// Dictate, at the end of the first line in a box `bw` wide.
pub fn mic_rect(top: f32, bw: f32) -> D2D_RECT_F {
    let cy = top + PAD + composer::LINE / 2.0;
    rect(bw - 36.0, cy - 14.0, bw - 8.0, cy + 14.0)
}

/// The GIF button's filled badge, centred in `r` at the emoji icon's `size`.
pub fn gif_button(dc: &ID2D1DeviceContext, r: D2D_RECT_F, size: f32, color: u32) {
    centered_icon(
        dc,
        Icon::Gif,
        (r.left + r.right) / 2.0,
        (r.top + r.bottom) / 2.0,
        size,
        color,
    );
}

fn remove_rect(t: D2D_RECT_F) -> D2D_RECT_F {
    rect(t.right - CORNER_HIT, t.top, t.right, t.top + CORNER_HIT)
}

fn spoiler_rect(t: D2D_RECT_F) -> D2D_RECT_F {
    let h = 2.0 * (CORNER_INSET + CORNER_R);
    rect(t.left, t.bottom - h, t.left + PILL_HIT_W, t.bottom)
}

fn retry_rect(t: D2D_RECT_F) -> D2D_RECT_F {
    let (cx, cy) = ((t.left + t.right) / 2.0, (t.top + t.bottom) / 2.0);
    rect(cx - 34.0, cy - 14.0, cx + 34.0, cy + 14.0)
}

fn inside(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Whether a tile opens a preview: its local original, or the upload.
pub fn previewable(d: &Draft) -> bool {
    d.upload.local_path.is_some()
        || d.upload
            .attachment
            .as_ref()
            .is_some_and(|a| a.url.is_some())
}

/// The control at box-local (x, y).
pub fn part_at(tiles: &[D2D_RECT_F], drafts: &[&Draft], top: f32, x: f32, y: f32) -> Option<Part> {
    if inside(attach_rect(top), x, y) {
        return Some(Part::Attach);
    }
    let k = tiles.iter().position(|t| inside(*t, x, y))?;
    let (t, d) = (tiles[k], drafts.get(k)?);
    if is_chip(t) {
        return if inside(chip_play(t), x, y) {
            Some(Part::Play(k))
        } else if inside(chip_remove(t), x, y) && !d.auto_send.as_ref().is_some_and(|s| s.sending) {
            Some(Part::Remove(k))
        } else if d.upload.error.is_some() && inside(chip_status(t), x, y) {
            Some(Part::Retry(k))
        } else {
            None
        };
    }
    Some(if inside(remove_rect(t), x, y) {
        Part::Remove(k)
    } else if inside(spoiler_rect(t), x, y) {
        Part::Spoiler(k)
    } else if d.upload.error.is_some() && inside(retry_rect(t), x, y) {
        Part::Retry(k)
    } else if previewable(d) {
        Part::Open(k)
    } else {
        return None;
    })
}

/// A part's box-local bounds.
pub fn part_rect(tiles: &[D2D_RECT_F], top: f32, part: Part) -> Option<D2D_RECT_F> {
    Some(match part {
        Part::Attach => attach_rect(top),
        // Placed by the box's width (`App::box_part_rect`).
        Part::Format(_)
        | Part::Gif
        | Part::Emoji
        | Part::Schedule
        | Part::Mic
        | Part::RemovePreview => return None,
        Part::Play(k) => chip_play(*tiles.get(k)?),
        Part::Remove(k) if is_chip(*tiles.get(k)?) => chip_remove(tiles[k]),
        Part::Retry(k) if is_chip(*tiles.get(k)?) => chip_status(tiles[k]),
        Part::Open(k) => *tiles.get(k)?,
        Part::Spoiler(k) => spoiler_rect(*tiles.get(k)?),
        Part::Remove(k) => remove_rect(*tiles.get(k)?),
        Part::Retry(k) => retry_rect(*tiles.get(k)?),
    })
}

/// A file's name, size and status, as egui's tile describes it.
pub fn describe(d: &Draft) -> String {
    let (status, _) = d.upload.status();
    let size = caper_client::uploads::size_label(d.upload.source_size, d.upload.stored_size);
    [d.upload.name.as_str(), size.as_str(), status.as_str()]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(", ")
}

/// A control's dark face over a tile, rounded by `radius`: Blackout at 72%
/// with a white rim at 20% over a soft shadow, lightened while hovered.
fn face(dc: &ID2D1DeviceContext, r: D2D_RECT_F, radius: f32, lit: bool) -> Result<()> {
    let round = |r: D2D_RECT_F, grow: f32, dy: f32| D2D1_ROUNDED_RECT {
        rect: rect(
            r.left - grow,
            r.top - grow + dy,
            r.right + grow,
            r.bottom + grow + dy,
        ),
        radiusX: radius + grow,
        radiusY: radius + grow,
    };
    unsafe {
        // The shadow: two soft steps one point down.
        dc.FillRoundedRectangle(&round(r, 1.5, 1.0), &alpha(dc, 0, 0.12)?);
        dc.FillRoundedRectangle(&round(r, 0.5, 1.0), &alpha(dc, 0, 0.23)?);
        dc.FillRoundedRectangle(
            &round(r, 0.0, 0.0),
            &alpha(dc, crate::theme::blackout(), 0.72)?,
        );
        if lit {
            dc.FillRoundedRectangle(&round(r, 0.0, 0.0), &alpha(dc, 0xFFFFFF, 0.12)?);
        }
        dc.DrawRoundedRectangle(&round(r, -0.5, 0.0), &alpha(dc, 0xFFFFFF, 0.2)?, 1.0, None);
    }
    Ok(())
}

/// A round face of radius `r` at (cx, cy).
fn disc(dc: &ID2D1DeviceContext, cx: f32, cy: f32, r: f32, lit: bool) -> Result<()> {
    face(dc, rect(cx - r, cy - r, cx + r, cy + r), r, lit)
}

/// Where a busy ring without a fraction has turned to, once a second.
fn spin() -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    if !crate::files::motion() {
        return 0.0;
    }
    let ms = START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis()
        % 1000;
    ms as f32 / 1000.0
}

/// A busy file's centred ring: a white track at 25% and the fraction
/// clockwise from the top, or a quarter turning while there is none.
fn ring(dc: &ID2D1DeviceContext, cx: f32, cy: f32, progress: Progress, opacity: f32) -> Result<()> {
    let r = (RING - RING_STROKE) / 2.0;
    let (start, sweep) = match progress {
        Progress::Known(f) => (0.0, f.clamp(0.0, 1.0)),
        Progress::Unknown => (spin(), 0.25),
    };
    let e = D2D1_ELLIPSE {
        point: windows_numerics::Vector2 { X: cx, Y: cy },
        radiusX: r,
        radiusY: r,
    };
    let fill = alpha(dc, ON_FACE, opacity)?;
    unsafe {
        dc.DrawEllipse(&e, &alpha(dc, 0xFFFFFF, 0.25 * opacity)?, RING_STROKE, None);
        if sweep >= 0.999 {
            dc.DrawEllipse(&e, &fill, RING_STROKE, None);
            return Ok(());
        }
        if sweep <= 0.0 {
            return Ok(());
        }
        let point = |t: f32| {
            let a = t * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            windows_numerics::Vector2 {
                X: cx + r * a.cos(),
                Y: cy + r * a.sin(),
            }
        };
        let factory = dc.GetFactory()?;
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.BeginFigure(point(start), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: point(start + sweep),
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if sweep > 0.5 {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        let caps = factory.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            },
            None,
        )?;
        dc.DrawGeometry(&path, &fill, RING_STROKE, &caps);
    }
    Ok(())
}

/// Whether a file is still preparing or uploading.
fn busy(u: &Upload) -> bool {
    u.attachment.is_none() && u.error.is_none()
}

fn centered_icon(dc: &ID2D1DeviceContext, icon: Icon, cx: f32, cy: f32, size: f32, color: u32) {
    let h = size / 2.0;
    icons::draw(dc, icon, rect(cx - h, cy - h, cx + h, cy + h), color, 1.0);
}

/// A composer button's icon centred in `r`, moving as `kind` while hovered.
fn moving_icon(
    dc: &ID2D1DeviceContext,
    icon: Icon,
    r: D2D_RECT_F,
    size: f32,
    color: u32,
    kind: crate::icon_motion::Kind,
    hovered: bool,
) {
    let (cx, cy, h) = (
        (r.left + r.right) / 2.0,
        (r.top + r.bottom) / 2.0,
        size / 2.0,
    );
    crate::icon_motion::draw(
        dc,
        icon,
        rect(cx - h, cy - h, cx + h, cy + h),
        color,
        1.0,
        (crate::icon_motion::Surface::Composer, kind, 0),
        hovered,
    );
}

/// A staged recording: Play or Pause, its waveform, its length (or what
/// remains while it plays), the upload's progress or Retry upload, and
/// Remove (egui's `voice_chip`).
fn chip(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    d: &Draft,
    prepared: &Arc<caper_client::uploads::Prepared>,
    view: Option<&crate::playback::View>,
    t: D2D_RECT_F,
) -> Result<()> {
    let u = &d.upload;
    fill_round(dc, t, RADIUS_ITEM, &g.brushes.surface);
    let edge = if u.error.is_some() {
        &g.brushes.error
    } else {
        &g.brushes.border
    };
    stroke_round(dc, t, RADIUS_ITEM, edge);
    let view = view.filter(|v| v.id == crate::playback::staged_id(prepared));
    let playing = view.is_some_and(|v| v.playing);
    let p = chip_play(t);
    let (cx, cy) = ((p.left + p.right) / 2.0, (p.top + p.bottom) / 2.0);
    let disc = D2D1_ELLIPSE {
        point: windows_numerics::Vector2 { X: cx, Y: cy },
        radiusX: 14.0,
        radiusY: 14.0,
    };
    unsafe { dc.FillEllipse(&disc, &g.solid(crate::theme::action())?) };
    let nudge = if playing { 0.0 } else { 1.0 };
    icons::draw(
        dc,
        if playing { Icon::Pause } else { Icon::Play },
        rect(
            p.left + 8.0 + nudge,
            p.top + 8.0,
            p.right - 8.0 + nudge,
            p.bottom - 8.0,
        ),
        crate::theme::on_action(),
        1.0,
    );
    let r = chip_remove(t);
    if !d.auto_send.as_ref().is_some_and(|s| s.sending) {
        centered_icon(
            dc,
            Icon::Close,
            (r.left + r.right) / 2.0,
            (r.top + r.bottom) / 2.0,
            14.0,
            crate::theme::text_muted(),
        );
    }
    let duration = prepared.duration_ms.unwrap_or(0);
    let position = view.and_then(|v| v.position);
    let shown = duration.saturating_sub(position.unwrap_or(0));
    let time = line(
        g,
        &caper_client::voice_note::duration_label(shown),
        &g.formats.file_detail,
        1e6,
    )?;
    let tm = gfx::metrics(&time);
    let time_left = r.left - 6.0 - tm.widthIncludingTrailingWhitespace.max(26.0);
    crate::text::draw(dc, &time, time_left, t.top + 10.0, &g.brushes.muted);
    let wave = rect(p.right + 8.0, t.top + 10.0, time_left - 6.0, t.top + 26.0);
    let played = match position {
        Some(position) if duration > 0 => position as f32 / duration as f32,
        _ => 0.0,
    };
    let peaks = prepared.voice.as_ref().and_then(|v| v.waveform.as_deref());
    crate::playback::waveform(g, dc, wave, peaks, played)?;
    let s = chip_status(t);
    if u.error.is_some() || d.auto_send.is_some() {
        let label = match (u.error.is_some(), d.auto_send.is_some()) {
            (true, true) => "Retry sending voice message",
            (true, false) => "Retry upload",
            _ => "Sending voice message…",
        };
        let l = line(g, label, &g.formats.file_detail, s.right - s.left)?;
        let m = gfx::metrics(&l);
        crate::text::draw(
            dc,
            &l,
            s.left,
            (s.top + s.bottom - m.height) / 2.0,
            if u.error.is_some() {
                &g.brushes.error
            } else {
                &g.brushes.muted
            },
        );
    } else if u.attachment.is_none() {
        let track = rect(
            s.left,
            (s.top + s.bottom) / 2.0 - 1.0,
            s.right,
            (s.top + s.bottom) / 2.0 + 1.0,
        );
        fill_round(dc, track, 1.0, &g.brushes.border);
        if let Progress::Known(f) = u.status().1 {
            let done = rect(
                track.left,
                track.top,
                track.left + (track.right - track.left) * f.clamp(0.0, 1.0),
                track.bottom,
            );
            fill_round(dc, done, 1.0, &g.brushes.terracotta);
        }
    }
    Ok(())
}

/// File `k`'s tile; `hover` is the box's control under the pointer.
pub fn tile(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    d: &Draft,
    t: D2D_RECT_F,
    k: usize,
    hover: Option<Part>,
) -> Result<()> {
    let u = &d.upload;
    let (cx, cy) = ((t.left + t.right) / 2.0, (t.top + t.bottom) / 2.0);
    fill_round(dc, t, RADIUS_ITEM, &g.brushes.surface);
    if u.spoiler {
        if let Some(c) = &d.cover {
            cover(dc, c, t, RADIUS_ITEM)?;
            fill_round(dc, t, RADIUS_ITEM, &alpha(dc, 0, 70.0 / 255.0)?);
        }
    } else if let Some(b) = &d.bitmap {
        cover(dc, b, t, RADIUS_ITEM)?;
    } else if u.kind != AttachmentKind::Video {
        centered_icon(
            dc,
            Icon::FileText,
            cx,
            cy - 8.0,
            24.0,
            crate::theme::text_muted(),
        );
        let l = line(
            g,
            &drafts::kind_label(&u.name),
            &g.formats.file_detail,
            TILE,
        )?;
        let m = gfx::metrics(&l);
        crate::text::draw(
            dc,
            &l,
            cx - m.widthIncludingTrailingWhitespace / 2.0,
            cy + 12.0 - m.height / 2.0,
            &g.brushes.muted,
        );
    }
    // The centre holds the busy ring over a scrim (fading out once uploaded
    // rather than snapping away), Retry after a failure, else the spoiler eye
    // or a video's play mark.
    let shade = if busy(u) {
        Some(1.0)
    } else {
        u.settling().filter(|_| crate::files::motion())
    };
    if let Some(opacity) = shade {
        fill_round(
            dc,
            t,
            RADIUS_ITEM,
            &alpha(dc, crate::theme::blackout(), 0.45 * opacity)?,
        );
        ring(dc, cx, cy, u.status().1, opacity)?;
    }
    if !busy(u) && u.error.is_none() && (u.spoiler || u.kind == AttachmentKind::Video) {
        disc(dc, cx, cy, CORNER_R, false)?;
        let icon = if u.spoiler { Icon::EyeOff } else { Icon::Play };
        centered_icon(dc, icon, cx, cy, 12.0, ON_FACE);
    }
    let edge = if u.error.is_some() {
        &g.brushes.error
    } else {
        &g.brushes.border
    };
    stroke_round(dc, t, RADIUS_ITEM, edge);
    if u.error.is_some() {
        let r = retry_rect(t);
        fill_round(dc, r, RADIUS, &g.brushes.blackout);
        stroke_round(dc, r, RADIUS, &g.brushes.border);
        let l = line(g, "Retry", &g.formats.file_detail, 1e6)?;
        let m = gfx::metrics(&l);
        let w = 14.0 + 5.0 + m.widthIncludingTrailingWhitespace;
        let x = (r.left + r.right - w) / 2.0;
        centered_icon(dc, Icon::Retry, x + 7.0, cy, 14.0, crate::theme::text());
        crate::text::draw(dc, &l, x + 19.0, cy - m.height / 2.0, &g.brushes.text);
    }
    // Remove top-right, usable while busy; the Spoiler pill diagonally
    // opposite, so a slip meant for one never lands on the other.
    let (rx, ry) = (
        t.right - CORNER_INSET - CORNER_R,
        t.top + CORNER_INSET + CORNER_R,
    );
    disc(dc, rx, ry, CORNER_R, hover == Some(Part::Remove(k)))?;
    icons::draw(
        dc,
        Icon::Close,
        rect(rx - 6.0, ry - 6.0, rx + 6.0, ry + 6.0),
        ON_FACE,
        1.0,
    );
    // The pill: eye 12, a gap of 4 and "Spoiler", padded 7 and 9.
    let l = line(g, "Spoiler", &g.formats.tile_pill, 1e6)?;
    let m = gfx::metrics(&l);
    let (left, bottom) = (t.left + CORNER_INSET, t.bottom - CORNER_INSET);
    let pill = rect(
        left,
        bottom - 2.0 * CORNER_R,
        left + 7.0 + 12.0 + 4.0 + m.widthIncludingTrailingWhitespace + 9.0,
        bottom,
    );
    face(dc, pill, CORNER_R, hover == Some(Part::Spoiler(k)))?;
    let icon = if u.spoiler { Icon::Eye } else { Icon::EyeOff };
    centered_icon(dc, icon, left + 7.0 + 6.0, bottom - CORNER_R, 12.0, ON_FACE);
    crate::text::draw(
        dc,
        &l,
        left + 7.0 + 12.0 + 4.0,
        bottom - CORNER_R - m.height / 2.0,
        &alpha(dc, ON_FACE, 1.0)?,
    );
    Ok(())
}

/// The notice while a send waits for its files, as on every client.
pub const UPLOAD_WAIT: &str = "Uploading… Your message sends when every file is ready.";
/// The notice while an inline edit waits for newly attached files.
pub const EDIT_UPLOAD_WAIT: &str = "Uploading… Your edit saves when every file is ready.";

/// Draws the box's files, notice (calm ones muted, errors in the error
/// colour), Attach files, Dictate (`mic`: the box's
/// width and whether it can record) and, while GIFs are available, Send
/// a GIF (bright while its picker is open).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    drafts: &[&Draft],
    tiles: &[D2D_RECT_F],
    top: f32,
    notice: Option<(&str, bool)>,
    can_attach: bool,
    gif: Option<(f32, bool)>,
    emoji: bool,
    schedule: Option<bool>,
    mic: (f32, bool),
    voice: Option<&crate::playback::View>,
    hover: Option<Part>,
) -> Result<()> {
    let (bw, recordable) = mic;
    if let Some(schedulable) = schedule {
        let r = schedule_rect(top, bw, gif.is_some());
        let schedule_hover = schedulable && hover == Some(Part::Schedule);
        if schedule_hover {
            fill_round(dc, r, RADIUS_PILL, &g.brushes.hover);
        }
        centered_icon(
            dc,
            Icon::Clock,
            (r.left + r.right) / 2.0,
            (r.top + r.bottom) / 2.0,
            16.0,
            if schedule_hover {
                crate::theme::text()
            } else if schedulable {
                crate::theme::text_muted()
            } else {
                crate::theme::border()
            },
        );
    }
    let m = mic_rect(top, bw);
    let mic_hover = recordable && hover == Some(Part::Mic);
    if mic_hover {
        fill_round(dc, m, RADIUS_PILL, &g.brushes.hover);
    }
    moving_icon(
        dc,
        Icon::Mic,
        m,
        16.0,
        if mic_hover {
            crate::theme::text()
        } else if recordable {
            crate::theme::text_muted()
        } else {
            crate::theme::border()
        },
        crate::icon_motion::Kind::Mic,
        mic_hover,
    );
    let e = emoji_rect(top, bw);
    let emoji_hover = hover == Some(Part::Emoji);
    if emoji_hover {
        fill_round(dc, e, RADIUS_PILL, &g.brushes.hover);
    }
    moving_icon(
        dc,
        Icon::Smile,
        e,
        16.0,
        if emoji || emoji_hover {
            crate::theme::text()
        } else {
            crate::theme::text_muted()
        },
        crate::icon_motion::Kind::Emoji,
        emoji_hover,
    );
    if let Some((bw, open)) = gif {
        let r = gif_rect(top, bw);
        let gif_hover = hover == Some(Part::Gif);
        if gif_hover {
            fill_round(dc, r, RADIUS_PILL, &g.brushes.hover);
        }
        moving_icon(
            dc,
            Icon::Gif,
            r,
            16.0,
            if open || gif_hover {
                crate::theme::text()
            } else {
                crate::theme::text_muted()
            },
            crate::icon_motion::Kind::Gif,
            gif_hover,
        );
    }
    for (k, (d, t)) in drafts.iter().zip(tiles).enumerate() {
        match d.upload.voice() {
            Some(prepared) => chip(g, dc, d, prepared, voice, *t)?,
            None => tile(g, dc, d, *t, k, hover)?,
        }
    }
    if let Some((text, calm)) = notice {
        let l = line(g, text, &g.formats.file_detail, 1e6)?;
        crate::text::draw(
            dc,
            &l,
            PAD,
            top - NOTICE_H + (NOTICE_H - gfx::metrics(&l).height) / 2.0,
            if calm {
                &g.brushes.muted
            } else {
                &g.brushes.error
            },
        );
    }
    let a = attach_rect(top);
    let attach_hover = can_attach && hover == Some(Part::Attach);
    if attach_hover {
        fill_round(dc, a, RADIUS_PILL, &g.brushes.hover);
    }
    let color = if attach_hover {
        crate::theme::text()
    } else if can_attach {
        crate::theme::text_muted()
    } else {
        crate::theme::border()
    };
    moving_icon(
        dc,
        Icon::Plus,
        a,
        18.0,
        color,
        crate::icon_motion::Kind::Plus,
        attach_hover,
    );
    Ok(())
}

/// The system file dialog on its own thread (it blocks while open), its
/// choice posted back to the window.
pub fn pick(hwnd: HWND) -> Receiver<Vec<PathBuf>> {
    pick_files_or_picture(hwnd, false, "Upload a file")
}

/// One private profile picture; uploading still waits for Save profile.
pub fn pick_picture(hwnd: HWND) -> Receiver<Vec<PathBuf>> {
    pick_files_or_picture(hwnd, true, "Choose profile picture")
}

/// One picture, under the file dialog's `title`.
pub fn pick_picture_titled(hwnd: HWND, title: &'static str) -> Receiver<Vec<PathBuf>> {
    pick_files_or_picture(hwnd, true, title)
}

fn pick_files_or_picture(hwnd: HWND, picture: bool, title: &'static str) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        let owner = HWND(raw as _);
        let files = unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                Vec::new()
            } else {
                let files = dialog(owner, picture, title).unwrap_or_default();
                CoUninitialize();
                files
            }
        };
        let _ = tx.send(files);
        unsafe {
            let _ = PostMessageW(Some(owner), crate::live::WM_LIVE, WPARAM(0), LPARAM(0));
        }
    });
    rx
}

/// "Upload a file": any files, several at once. Cancel chooses none.
unsafe fn dialog(owner: HWND, picture: bool, title: &str) -> Result<Vec<PathBuf>> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = d.GetOptions()? | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM;
        d.SetOptions(if picture {
            options
        } else {
            options | FOS_ALLOWMULTISELECT
        })?;
        let filter = HSTRING::from(
            caper_client::pictures::PICKER_EXTENSIONS
                .iter()
                .map(|ext| format!("*.{ext}"))
                .collect::<Vec<_>>()
                .join(";"),
        );
        let title = HSTRING::from(title);
        d.SetTitle(PCWSTR(title.as_ptr()))?;
        if picture {
            d.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("Pictures"),
                pszSpec: PCWSTR(filter.as_ptr()),
            }])?;
        }
        if d.Show(Some(owner)).is_err() {
            return Ok(Vec::new());
        }
        let items = d.GetResults()?;
        let mut out = Vec::new();
        for i in 0..items.GetCount()? {
            let path = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            out.push(PathBuf::from(path.to_string()?));
            CoTaskMemFree(Some(path.0 as _));
        }
        Ok(out)
    }
}

/// The files in a drop or a copied file list (folders are skipped).
pub fn drop_files(drop: HDROP) -> Vec<PathBuf> {
    unsafe {
        let n = DragQueryFileW(drop, u32::MAX, None);
        (0..n)
            .filter_map(|i| {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(drop, i, Some(&mut buf));
                let path = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
                path.is_file().then_some(path)
            })
            .collect()
    }
}

/// The clipboard's bytes in `format`, if it holds that format.
unsafe fn clipboard_bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        if IsClipboardFormatAvailable(format).is_err() {
            return None;
        }
        let h = HGLOBAL(GetClipboardData(format).ok()?.0);
        let p = GlobalLock(h).cast::<u8>();
        if p.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(p, GlobalSize(h)).to_vec();
        let _ = GlobalUnlock(h);
        Some(bytes)
    }
}

/// A clipboard DIB as a BMP file: the file header the format leaves out.
fn bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(dib.get(i..i + 4)?.try_into().ok()?));
    let header = u32_at(0)?;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = u32_at(16)?;
    let used = u32_at(32)?;
    let masks = if header == 40 && compression == 3 {
        12
    } else {
        0
    };
    let palette = if used > 0 {
        used
    } else if bits <= 8 {
        1 << bits
    } else {
        0
    };
    let offset = 14 + header + masks + palette * 4;
    let mut out = Vec::with_capacity(14 + dib.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(14 + dib.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// What a paste attaches: copied files, else a copied picture saved as a
/// PNG the draft keeps (egui's "Pasted image.png"). Empty for text.
pub(crate) fn clipboard_files(hwnd: HWND) -> Vec<(PathBuf, Option<Arc<Scratch>>)> {
    // Only copies while the clipboard is open: other apps wait for it, so a
    // large picture's PNG encoding happens after it closes.
    let (files, png, dib) = unsafe {
        if !crate::open_clipboard(hwnd) {
            return Vec::new();
        }
        let copied = if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            let files = GetClipboardData(CF_HDROP.0 as u32)
                .map(|h| drop_files(HDROP(h.0)))
                .unwrap_or_default();
            (files, None, None)
        } else {
            let png = clipboard_bytes(RegisterClipboardFormatW(w!("PNG")));
            let dib = png
                .is_none()
                .then(|| clipboard_bytes(CF_DIB.0 as u32))
                .flatten();
            (Vec::new(), png, dib)
        };
        let _ = CloseClipboard();
        copied
    };
    if !files.is_empty() {
        return files.into_iter().map(|p| (p, None)).collect();
    }
    let picture = png.or_else(|| {
        let image =
            image::load_from_memory_with_format(&bmp(&dib?)?, image::ImageFormat::Bmp).ok()?;
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(out.into_inner())
    });
    picture
        .and_then(|bytes| {
            let scratch = Arc::new(Scratch::new("png"));
            std::fs::write(scratch.path(), bytes).ok()?;
            Some(vec![(scratch.path().to_path_buf(), Some(scratch))])
        })
        .unwrap_or_default()
}

impl App {
    /// The open channel's composer files, their tiles in a box `bw` wide,
    /// the height above the text, and the notice line.
    pub fn box_files(&self, bw: f32) -> (Vec<&Draft>, Vec<D2D_RECT_F>, f32, Option<String>) {
        let Some(live) = &self.live else {
            return (Vec::new(), Vec::new(), 0.0, None);
        };
        let drafts = live.visible_drafts();
        let failed = drafts.iter().filter(|d| d.upload.error.is_some()).count();
        let notice = drafts::failed_notice(failed)
            .or_else(|| self.attach_error.clone())
            .or_else(|| {
                self.edit
                    .as_ref()
                    .is_some_and(|e| e.waiting_uploads)
                    .then(|| EDIT_UPLOAD_WAIT.to_string())
            })
            .or_else(|| self.send_waiting.is_some().then(|| UPLOAD_WAIT.to_string()));
        let voice: Vec<bool> = drafts.iter().map(|d| d.upload.voice().is_some()).collect();
        let (tiles, top) = strip(&voice, bw, notice.is_some());
        (drafts, tiles, top, notice)
    }

    /// Client rect of the main composer's floating formatting toolbar, when visible.
    pub fn main_format_bar_rect(&self) -> Option<overlay::Rect> {
        if !self.chat_shown()
            || self.dm_bar().is_some()
            || self.rec().is_some()
            || self.dialog.is_some()
            || !self.composer.shows_format()
        {
            return None;
        }
        let (bx, by, _, _) = self.box_rect();
        let origin_x = bx + PAD + self.composer.inset.0;
        let target_x = self
            .composer
            .selection_mid_x()
            .map_or(origin_x, |mx| origin_x + mx)
            - composer::FORMAT_BAR_W / 2.0;
        let max_x = (self.w - composer::FORMAT_BAR_W - 12.0).max(8.0);
        let min_x = (bx + 4.0).min(max_x).max(8.0);
        let x = target_x.clamp(min_x, max_x).floor();
        let y = (by - composer::FORMAT_BAR_H - composer::FORMAT_BAR_GAP)
            .max(52.0)
            .floor();
        Some((x, y, composer::FORMAT_BAR_W, composer::FORMAT_BAR_H))
    }

    /// The composer box's height for width `bw`, its text laid out after
    /// Attach files and below the files.
    pub fn box_height(&mut self, bw: f32) -> Result<f32> {
        if let Some(bar) = self.dm_bar() {
            return Ok(bar.layout(&self.g, bw)?.1);
        }
        if self.rec().is_some() {
            return Ok(self.rec_height(bw));
        }
        let card = if self.preview_card().is_some() {
            crate::preview::PREVIEW_H
        } else {
            0.0
        };
        self.composer.inset_bottom = card;
        let top = self.box_files(bw).2;
        let left = if self.live.is_some() { ATTACH_W } else { 0.0 };
        let right = match (self.live.is_some(), self.gif_shown()) {
            (true, true) => MIC_W + EMOJI_W + GIF_W,
            (true, false) => MIC_W + EMOJI_W,
            _ => 0.0,
        };
        self.composer.inset = (left, top);
        Ok(top
            + card
            + self
                .composer
                .relayout(&self.g, bw - 2.0 * PAD - left - right)?)
    }

    /// Whether the composer offers GIFs (KLIPY answered for this account).
    pub fn gif_shown(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.can_gif())
    }

    /// The composer box's control under client point (x, y).
    pub fn box_part_at(&self, x: f32, y: f32) -> Option<Part> {
        if !self.chat_shown() {
            return None;
        }
        if let Some((fx, fy, fw, fh)) = self.main_format_bar_rect()
            && x >= fx
            && x < fx + fw
            && y >= fy
            && y < fy + fh
        {
            for style in composer::Style::ALL {
                let (lx, ly, lw, lh) = composer::format_bar_button_local(style);
                let (bx, by) = (fx + lx, fy + ly);
                if x >= bx && x < bx + lw && y >= by && y < by + lh {
                    return Some(Part::Format(style));
                }
            }
        }
        if self.live.is_none()
            || !self.in_box(x, y)
            || self.dm_bar().is_some()
            || self.rec().is_some()
        {
            return None;
        }
        let (bx, by, bw, _) = self.box_rect();
        let (drafts, tiles, top, _) = self.box_files(bw);
        if inside(mic_rect(top, bw), x - bx, y - by) {
            return Some(Part::Mic);
        }
        if self.preview_card().is_some()
            && inside(
                crate::preview::remove_rect(crate::preview::card_rect(bw, self.box_h)),
                x - bx,
                y - by,
            )
        {
            return Some(Part::RemovePreview);
        }
        if inside(emoji_rect(top, bw), x - bx, y - by) {
            return Some(Part::Emoji);
        }
        if self.gif_shown() && inside(gif_rect(top, bw), x - bx, y - by) {
            return Some(Part::Gif);
        }
        part_at(&tiles, &drafts, top, x - bx, y - by)
    }

    /// The composer box's controls, in reading order (for UI Automation).
    pub fn box_parts(&self) -> Vec<Part> {
        if self.dm_bar().is_some() || self.rec().is_some() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.main_format_bar_rect().is_some() {
            out.extend(composer::Style::ALL.map(Part::Format));
        }
        if self.live.is_none() {
            return out;
        }
        let (_, _, bw, _) = self.box_rect();
        let (drafts, ..) = self.box_files(bw);
        for (k, d) in drafts.iter().enumerate() {
            if d.upload.voice().is_some() {
                out.push(Part::Play(k));
                if d.upload.error.is_some() {
                    out.push(Part::Retry(k));
                }
                if !d.auto_send.as_ref().is_some_and(|s| s.sending) {
                    out.push(Part::Remove(k));
                }
                continue;
            }
            if previewable(d) {
                out.push(Part::Open(k));
            }
            if d.upload.error.is_some() {
                out.push(Part::Retry(k));
            }
            out.extend([Part::Spoiler(k), Part::Remove(k)]);
        }
        out.push(Part::Attach);
        if self.gif_shown() {
            out.push(Part::Gif);
        }
        out.push(Part::Emoji);
        if self.edit.is_none() {
            out.push(Part::Mic);
        }
        if self.preview_card().is_some() {
            out.push(Part::RemovePreview);
        }
        out
    }

    pub fn box_part_rect(&self, part: Part) -> Option<overlay::Rect> {
        if let Part::Format(style) = part {
            let (fx, fy, _, _) = self.main_format_bar_rect()?;
            let (x, y, w, h) = composer::format_bar_button_local(style);
            return Some((fx + x, fy + y, w, h));
        }
        let (bx, by, bw, _) = self.box_rect();
        let (_, tiles, top, _) = self.box_files(bw);
        let r = match part {
            Part::Gif => gif_rect(top, bw),
            Part::Schedule if self.schedule_shown() => schedule_rect(top, bw, self.gif_shown()),
            Part::Schedule => return None,
            Part::Emoji => emoji_rect(top, bw),
            Part::Mic => mic_rect(top, bw),
            Part::RemovePreview => {
                crate::preview::remove_rect(crate::preview::card_rect(bw, self.box_h))
            }
            _ => part_rect(&tiles, top, part)?,
        };
        Some((bx + r.left, by + r.top, r.right - r.left, r.bottom - r.top))
    }

    pub fn box_part_label(&self, part: Part) -> String {
        let (_, _, bw, _) = self.box_rect();
        let (drafts, ..) = self.box_files(bw);
        let file = |k: usize| drafts.get(k).map(|d| (describe(d), d));
        match part {
            Part::Format(style) => style.name().into(),
            Part::Attach => match &self.live {
                Some(_) if self.edit_blocks_attach() => "GIF messages can’t include files.".into(),
                Some(live) if live.can_attach() => "Attach files".into(),
                Some(live) => live.attach_unavailable().into(),
                None => String::new(),
            },
            Part::Gif => "Send a GIF".into(),
            Part::Emoji => "Insert emoji".into(),
            Part::Schedule => if self.schedule_enabled() {
                "Schedule message"
            } else {
                "Type a message to schedule"
            }
            .into(),
            Part::Mic => "Dictate".into(),
            Part::RemovePreview => "Remove link preview".into(),
            Part::Play(k) => {
                let playing = drafts
                    .get(k)
                    .and_then(|d| d.upload.voice())
                    .zip(self.playback.view())
                    .is_some_and(|(p, v)| v.playing && v.id == crate::playback::staged_id(p));
                if playing {
                    "Pause voice message".into()
                } else {
                    "Play voice message".into()
                }
            }
            Part::Remove(k) if drafts.get(k).is_some_and(|d| d.upload.voice().is_some()) => {
                "Remove voice message".into()
            }
            Part::Retry(k) if drafts.get(k).is_some_and(|d| d.upload.voice().is_some()) => {
                if drafts[k].auto_send.is_some() {
                    "Retry sending voice message"
                } else {
                    "Retry upload"
                }
                .into()
            }
            Part::Open(k) => file(k).map_or_else(String::new, |(s, _)| format!("Preview {s}")),
            Part::Spoiler(k) => file(k).map_or_else(String::new, |(_, d)| {
                if d.upload.spoiler {
                    format!("Remove spoiler from {}", d.upload.name)
                } else {
                    format!("Mark {} as spoiler", d.upload.name)
                }
            }),
            Part::Remove(k) => file(k).map_or_else(String::new, |(s, _)| format!("Remove {s}")),
            Part::Retry(k) => file(k).map_or_else(String::new, |(_, d)| {
                format!("Retry uploading {}", d.upload.name)
            }),
        }
    }

    /// A click (or UIA Invoke) on a composer box control.
    pub fn box_activate(&mut self, part: Part) {
        match part {
            Part::Format(style) => {
                if self.box_part_rect(part).is_some() && self.composer.toggle(style) {
                    self.composer_changed();
                }
                return;
            }
            Part::Attach => {
                return self.open_attach_menu();
            }
            Part::Gif => {
                self.toggle_gifs(None);
                return;
            }
            Part::Emoji => return self.toggle_composer_emoji(None),
            Part::Schedule => {
                if self.edit.is_none() {
                    self.open_schedule();
                }
                return;
            }
            Part::Mic => {
                self.start_recording();
                return;
            }
            Part::RemovePreview => return self.remove_preview(),
            _ => {}
        }
        let (_, _, bw, _) = self.box_rect();
        let (drafts, ..) = self.box_files(bw);
        if let Part::Play(k) = part {
            if let Some(prepared) = drafts.get(k).and_then(|d| d.upload.voice()).cloned() {
                self.play_staged(&prepared);
            }
            return;
        }
        let k = match part {
            Part::Open(k) | Part::Spoiler(k) | Part::Remove(k) | Part::Retry(k) => k,
            Part::Format(_)
            | Part::Attach
            | Part::Gif
            | Part::Emoji
            | Part::Schedule
            | Part::Mic
            | Part::Play(_)
            | Part::RemovePreview => return,
        };
        let Some(d) = drafts.get(k) else { return };
        let key = d.upload.key;
        // The local original opens as it is; an uploaded file by its URL.
        let open = d
            .upload
            .local_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| d.upload.attachment.as_ref().and_then(|a| a.url.clone()));
        if matches!(part, Part::Open(_)) && self.open_attachment_editor(key) {
            return;
        }
        let Some(live) = &mut self.live else { return };
        match part {
            Part::Open(_) => {
                if let Some(target) = open {
                    crate::open_link(&target);
                }
                return;
            }
            Part::Spoiler(_) => live.toggle_spoiler(key),
            Part::Remove(_) => {
                live.remove_draft(key);
                self.attach_error = None;
            }
            Part::Retry(_) => live.retry_draft(key),
            Part::Format(_)
            | Part::Attach
            | Part::Gif
            | Part::Emoji
            | Part::Schedule
            | Part::Mic
            | Part::Play(_)
            | Part::RemovePreview => {}
        }
        self.drafts_changed();
    }

    /// Attach files: the system dialog, unless one is open or uploads are
    /// unavailable.
    pub fn pick_files(&mut self) {
        if self.file_dialog.is_some() || !self.live.as_ref().is_some_and(|l| l.can_attach()) {
            return;
        }
        self.file_dialog = Some(FileDialog {
            thread_root: None,
            rx: pick(self.hwnd),
        });
    }

    /// Attach files to the open thread via the system dialog.
    pub fn pick_thread_files(&mut self) {
        let Some(root) = self.thread.as_ref().map(|t| t.root.clone()) else {
            return;
        };
        if self.file_dialog.is_some() || !self.live.as_ref().is_some_and(|l| l.can_attach()) {
            return;
        }
        self.file_dialog = Some(FileDialog {
            thread_root: Some(root),
            rx: pick(self.hwnd),
        });
    }

    /// The dialog's choice, once made.
    pub fn poll_file_dialog(&mut self) {
        let result = self.file_dialog.as_ref().and_then(|d| d.rx.try_recv().ok());
        let Some(paths) = result else { return };
        let target = self.file_dialog.take().and_then(|d| d.thread_root);
        let files = paths.into_iter().map(|p| (p, None)).collect();
        match target {
            Some(root) => {
                if self.thread.as_ref().is_some_and(|t| t.root == root) {
                    self.attach_thread(&root, files);
                }
            }
            None => self.attach(files),
        }
    }

    /// Files dropped on the window.
    pub fn dropped(&mut self, drop: HDROP) {
        let mut point = POINT::default();
        let client = unsafe { DragQueryPoint(drop, &mut point).as_bool() };
        let files = drop_files(drop);
        unsafe { DragFinish(drop) };
        if client {
            self.drop_paths(point, files);
        }
    }

    /// Ctrl+V in the composer: copied files or a picture attach; text
    /// pastes as usual (false).
    pub fn paste_files(&mut self) -> bool {
        if !self.live.as_ref().is_some_and(|l| l.can_attach()) {
            return false;
        }
        let files = clipboard_files(self.hwnd);
        if files.is_empty() {
            return false;
        }
        if self.edit_blocks_attach() {
            self.attach_error = Some("GIF messages can’t include files.".into());
            self.drafts_changed();
            return true;
        }
        self.attach(files);
        true
    }

    /// Ctrl+V in the thread composer: copied files or a picture attach to
    /// the open thread; text pastes as usual (false).
    pub fn paste_thread_files(&mut self) -> bool {
        let Some(root) = self.thread.as_ref().map(|t| t.root.clone()) else {
            return false;
        };
        if !self.live.as_ref().is_some_and(|l| l.can_attach()) {
            return false;
        }
        let files = clipboard_files(self.hwnd);
        if files.is_empty() {
            return false;
        }
        self.attach_thread(&root, files);
        true
    }

    fn attach_thread(&mut self, root: &str, files: Vec<(PathBuf, Option<Arc<Scratch>>)>) {
        if files.is_empty() {
            return;
        }
        let Some(live) = &mut self.live else { return };
        let error = live.add_files(files, Some(root));
        if let Some(t) = &mut self.thread
            && t.root == root
        {
            t.attach_error = error;
        }
        self.drafts_changed();
    }

    fn attach(&mut self, files: Vec<(PathBuf, Option<Arc<Scratch>>)>) {
        if files.is_empty() {
            return;
        }
        if self.edit_blocks_attach() {
            self.attach_error = Some("GIF messages can’t include files.".into());
            self.drafts_changed();
            return;
        }
        let Some(live) = &mut self.live else { return };
        self.attach_error = live.add_files(files, None);
        self.drafts_changed();
    }

    /// Releases removed files whose grace ended and turns busy rings that
    /// have no fraction, then waits for whichever is next.
    pub fn drafts_tick(&mut self) {
        let Some(live) = &mut self.live else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_DRAFTS);
            }
            return;
        };
        let parked = live.release_expired(std::time::Instant::now());
        let spinning = crate::files::motion()
            && live.drafts.iter().any(|d| {
                d.upload.voice().is_none()
                    && (busy(&d.upload) && d.upload.status().1 == Progress::Unknown
                        || d.upload.settling().is_some())
            });
        if spinning {
            self.dirty.composer = true;
            self.dirty.thread_box = true;
            self.need = true;
        }
        let wait = if spinning {
            Some(std::time::Duration::from_millis(33))
        } else {
            parked
        };
        unsafe {
            match wait {
                Some(wait) => {
                    SetTimer(
                        Some(self.hwnd),
                        TIMER_DRAFTS,
                        (wait.as_millis() + 1).min(u32::MAX as u128) as u32,
                        None,
                    );
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_DRAFTS);
                }
            }
        }
    }

    /// The composer's files changed: the box relayouts and redraws, and a
    /// send waiting for them goes once they are all uploaded (or stops when
    /// one failed or the draft changed).
    pub fn drafts_changed(&mut self) {
        self.drafts_tick();
        self.thread_tools_changed();
        self.thread_files_changed();
        if self.edit.as_ref().is_some_and(|e| e.waiting_uploads)
            && let Some(live) = &self.live
        {
            let drafts = live.open_drafts();
            if drafts.iter().any(|d| d.upload.error.is_some()) {
                if let Some(e) = &mut self.edit {
                    e.waiting_uploads = false;
                    e.error = Some("Retry or remove the files that failed to upload.".into());
                }
                self.rebuild_edit_bar();
            } else if drafts
                .iter()
                .all(|d| !d.upload.uploading && !d.upload.needs_upload())
            {
                self.save_edit();
                return;
            }
        }
        if let Some((text, keys)) = &self.send_waiting
            && let Some(live) = &self.live
        {
            let drafts = live.open_drafts();
            let now: Vec<u64> = drafts.iter().map(|d| d.upload.key).collect();
            if *text != self.composer.text
                || now != *keys
                || drafts.iter().any(|d| d.upload.error.is_some())
            {
                self.send_waiting = None;
            } else if drafts
                .iter()
                .all(|d| !d.upload.uploading && !d.upload.needs_upload())
            {
                self.send_waiting = None;
                if let Err(e) = self.send() {
                    eprintln!("send failed: {e:?}");
                }
                return;
            }
        }
        self.composer_changed();
    }

    /// Sends the composer's text with its files: at once when they are
    /// uploaded, else when they finish. Returns whether it went now.
    pub fn send_files(&mut self, text: String) -> bool {
        let reply = self.reply.as_ref().map(|r| r.target.id.clone());
        let Some(live) = &mut self.live else {
            return false;
        };
        let keys: Vec<u64> = live.open_drafts().iter().map(|d| d.upload.key).collect();
        if live.send_with_files(text, reply, None) == Sent::Waiting {
            self.send_waiting = Some((self.composer.text.clone(), keys));
            self.drafts_changed();
            return false;
        }
        self.send_waiting = None;
        self.attach_error = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_is_empty_without_files_and_wraps_tiles_into_rows() {
        let squares = |n: usize| vec![false; n];
        assert_eq!(strip(&[], 600.0, false).1, 0.0);
        // Only the notice: the line and the box's top padding.
        assert_eq!(strip(&[], 600.0, true).1, PAD + NOTICE_H);
        // 600 wide holds (600 - 24 + 8) / 112 = 5 tiles a row.
        let (tiles, h) = strip(&squares(7), 600.0, false);
        assert_eq!(tiles[4].left, PAD + 4.0 * (TILE + GAP));
        assert_eq!((tiles[5].left, tiles[5].top), (PAD, PAD + TILE + GAP));
        assert_eq!(h, PAD + 2.0 * TILE + GAP);
        // A box narrower than one tile still shows them, one a row.
        let (tiles, _) = strip(&squares(2), 50.0, false);
        assert_eq!(tiles[1].top, PAD + TILE + GAP);
        // A recording's chip is wider and shorter; the row takes the tallest.
        let (tiles, h) = strip(&[true, false, false, false], 600.0, false);
        assert_eq!(tiles[0], rect(PAD, PAD, PAD + CHIP_W, PAD + CHIP_H));
        assert_eq!(tiles[3].left, PAD + CHIP_W + GAP + 2.0 * (TILE + GAP));
        let (tiles, h2) = strip(&[false, false, false, false, true], 600.0, false);
        assert_eq!((tiles[4].left, tiles[4].top), (PAD, PAD + TILE + GAP));
        assert_eq!((h, h2), (PAD + TILE, PAD + TILE + GAP + CHIP_H));
    }

    #[test]
    fn corners_beat_the_tile_and_retry_only_after_a_failure() {
        let mut upload = Upload::picked(1, "c".into(), None, "a.png".into(), Some("a.png".into()));
        let tiles = strip(&[false], 600.0, false).0;
        let t = tiles[0];
        let at = |d: &Draft, x: f32, y: f32| part_at(&tiles, &[d], 0.0, x, y);
        let d = Draft::new(Upload::picked(2, "c".into(), None, "b".into(), None));
        // Nothing to preview yet: the tile's middle is inert.
        assert_eq!(at(&d, t.left + 50.0, t.top + 50.0), None);
        upload.error = Some("Failed to upload.".into());
        let d = Draft::new(upload);
        assert_eq!(at(&d, t.right - 2.0, t.top + 2.0), Some(Part::Remove(0)));
        assert_eq!(at(&d, t.left + 2.0, t.bottom - 2.0), Some(Part::Spoiler(0)));
        assert_eq!(at(&d, t.left + 52.0, t.top + 52.0), Some(Part::Retry(0)));
        assert_eq!(at(&d, t.left + 52.0, t.top + 20.0), Some(Part::Open(0)));
        assert_eq!(at(&d, 20.0, attach_rect(0.0).top + 2.0), Some(Part::Attach));
    }

    #[test]
    fn a_clipboard_dib_gains_the_bmp_file_header() {
        // A 1×1 32-bit BI_BITFIELDS DIB: 40-byte header, 12 bytes of masks.
        let mut dib = vec![0u8; 40 + 12 + 4];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[16..20].copy_from_slice(&3u32.to_le_bytes());
        dib[40..44].copy_from_slice(&0x00FF_0000u32.to_le_bytes());
        dib[44..48].copy_from_slice(&0x0000_FF00u32.to_le_bytes());
        dib[48..52].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        dib[52..56].copy_from_slice(&[0x30, 0x20, 0x10, 0xFF]);
        let file = bmp(&dib).unwrap();
        assert_eq!(&file[0..2], b"BM");
        assert_eq!(
            u32::from_le_bytes(file[10..14].try_into().unwrap()),
            14 + 40 + 12
        );
        let image = image::load_from_memory_with_format(&file, image::ImageFormat::Bmp)
            .unwrap()
            .to_rgba8();
        assert_eq!(image.get_pixel(0, 0).0[..3], [0x10, 0x20, 0x30]);
    }
}
