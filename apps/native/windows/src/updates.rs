//! Self-updates (`caper_client::updates`), as in the egui client: a release
//! build checks for a newer signed release in the background; when one
//! exists, "Update available" sits above the account footer, and it opens
//! the review ("A fresh Caper is ready"), whose Restart to update starts
//! `caper-updater` and quits so it can swap the new build in and reopen.
use crate::gfx::{Gfx, fill_round, rect, stroke_round};
use crate::overlay::{Dialog, Kind, Part, Rect};
use crate::theme::*;
use crate::{App, EV_SCREEN, text};
use caper_client::state::Phase;
use caper_client::updates::{Available, DOWNLOAD_URL, Status, Updates};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GetForegroundWindow, IsIconic, IsWindowVisible, KillTimer,
    SetTimer,
};
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

/// The shine's timer, and its rhythm: one sweep of `--motion-slow` × 3
/// every six seconds.
pub const TIMER_SHINE: usize = 40;
const SHINE_EVERY: f32 = 6.0;
const SHINE_SWEEP: f32 = 0.26 * 3.0;
/// The prismatic edge, left to right (UpdateButtonShine's colours).
const SHINE_COLORS: [u32; 5] = [0xA780F2, 0x68AFEC, 0x63D2C1, 0xD7CD82, 0xE58BB7];
/// Repaints the review's version link while its hover fades.
pub const TIMER_RELEASE: usize = 48;
/// The version link's ↗: a 4-DIP gap and a 12-DIP icon after its text.
pub const RELEASE_ICON: f32 = 16.0;

/// egui's dock: a 36-DIP secondary button with 8 DIPs under it.
pub const DOCK_H: f32 = 36.0;
const DOCK_GAP: f32 = 8.0;

/// Settings follows the shared updater, including deferred and failed checks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Check {
    pub can_check: bool,
    pub status: Status,
    known: bool,
}

impl Check {
    pub fn new(updates: &Updates) -> Self {
        Self {
            can_check: updates.can_check(),
            status: updates.status(),
            known: updates.known_available().is_some(),
        }
    }

    pub fn message(&self) -> (String, bool) {
        let text = match &self.status {
            Status::UpToDate => "No newer published release is available.",
            Status::Available => "An update is available to review.",
            Status::Deferred if self.known => "An update is available to review.",
            Status::Deferred => "No new updates. Will check again shortly.",
            Status::Failed(error) => {
                return (format!("Could not check for updates: {error}"), true);
            }
            Status::Checking => "Checking for updates…",
            Status::Idle => "",
        };
        (text.into(), false)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub loading: bool,
    pub error: Option<String>,
    pub releases: Vec<Release>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub revision: String,
    /// "Version 2026.11.19.3", for releases older than the installed one;
    /// the installed release is already named at the top.
    pub label: Option<String>,
    pub highlights: Vec<(String, String)>,
}

impl History {
    pub fn finish(
        &mut self,
        result: &std::result::Result<caper_client::whats_new::Snapshot, String>,
    ) {
        self.loading = false;
        self.error = result.as_ref().err().cloned();
        self.releases = result
            .as_ref()
            .map(|s| {
                s.releases
                    .iter()
                    .rev()
                    .filter(|r| !r.highlights.is_empty())
                    .map(|r| Release {
                        revision: r.revision.clone(),
                        label: (r.revision != caper_client::whats_new::REVISION).then(|| {
                            r.version.as_ref().map_or_else(
                                || r.revision.chars().take(7).collect::<String>(),
                                |v| format!("Version {v}"),
                            )
                        }),
                        highlights: r
                            .highlights
                            .iter()
                            .map(|h| (h.title.clone(), h.body.clone()))
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
}

/// A line of the review's body.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Line {
    /// "The last update didn't finish", in the error colour.
    Failed,
    /// "What’s new".
    Heading,
    /// A highlight's title.
    Title,
    /// Everything else, muted.
    Body,
}

/// How a body line is set: the error's red, the small heading, a
/// highlight's bold title, or muted text.
pub fn line_format(g: &Gfx, line: Line) -> &IDWriteTextFormat {
    match line {
        Line::Failed => &g.formats.error,
        Line::Heading => &g.formats.section,
        Line::Title => &g.formats.direct_name,
        Line::Body => &g.formats.dialog_note,
    }
}

pub fn line_brush(g: &Gfx, line: Line) -> &ID2D1SolidColorBrush {
    match line {
        Line::Failed => &g.brushes.error,
        Line::Heading | Line::Title => &g.brushes.text,
        Line::Body => &g.brushes.muted,
    }
}

impl Dialog {
    /// Whether (x, y) is on the review's notes, which select like text.
    pub(crate) fn on_notes(&self, x: f32, y: f32) -> bool {
        self.kind == Kind::Update
            && self.parts.iter().any(|(p, (lx, ly, lw, lh))| {
                matches!(p, Part::Line(_)) && x >= *lx && x < lx + lw && y >= *ly && y < ly + lh
            })
    }

    /// The notes' position nearest (x, y): a line's start above it, its
    /// end below the last.
    pub(crate) fn notes_point(&self, g: &Gfx, x: f32, y: f32) -> Option<(u8, u32)> {
        let mut last = None;
        for (p, (lx, ly, lw, lh)) in &self.parts {
            let Part::Line(k) = *p else { continue };
            let Some((line, s)) = self.update_shown.get(k as usize) else {
                continue;
            };
            if y < *ly {
                return Some((k, 0));
            }
            let len = s.encode_utf16().count() as u32;
            if y < ly + lh {
                let l = crate::overlay::layout(g, s, line_format(g, *line), *lw).ok()?;
                return Some((k, crate::gfx::hit_point(&l, x - lx, y - ly).min(len)));
            }
            last = Some((k, len));
        }
        last
    }

    /// The word around (x, y) on the notes, for a double-click.
    pub(crate) fn notes_word(&self, g: &Gfx, x: f32, y: f32) -> Option<((u8, u32), (u8, u32))> {
        let (k, p) = self.notes_point(g, x, y)?;
        let text: Vec<u16> = self
            .update_shown
            .get(k as usize)?
            .1
            .encode_utf16()
            .collect();
        let word = |c: u16| char::from_u32(u32::from(c)).is_some_and(char::is_alphanumeric);
        let (mut s, mut e) = (p as usize, p as usize);
        while s > 0 && word(text[s - 1]) {
            s -= 1;
        }
        while e < text.len() && word(text[e]) {
            e += 1;
        }
        Some(((k, s as u32), (k, e as u32)))
    }

    /// Selects every line of the notes.
    pub(crate) fn notes_select_all(&mut self) {
        if let Some((k, (_, s))) = self.update_shown.iter().enumerate().next_back() {
            self.notes_sel = Some(((0, 0), (k as u8, s.encode_utf16().count() as u32)));
        }
    }

    fn notes_ordered(&self) -> Option<((u8, u32), (u8, u32))> {
        let (a, b) = self.notes_sel?;
        Some(if a <= b { (a, b) } else { (b, a) })
    }

    /// Line `k`'s selected UTF-16 range, when the selection covers some of it.
    pub(crate) fn notes_line_range(&self, k: u8) -> Option<(u32, u32)> {
        let (a, b) = self.notes_ordered()?;
        if k < a.0 || k > b.0 {
            return None;
        }
        let len = self.update_shown.get(k as usize)?.1.encode_utf16().count() as u32;
        let start = if k == a.0 { a.1.min(len) } else { 0 };
        let end = if k == b.0 { b.1.min(len) } else { len };
        (end > start).then_some((start, end))
    }

    /// The selected notes, one line per body line, for Ctrl+C.
    pub(crate) fn notes_selected(&self) -> Vec<u16> {
        let Some((a, b)) = self.notes_ordered() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for k in a.0..=b.0 {
            if k > a.0 {
                out.extend_from_slice(&[u16::from(b'\r'), u16::from(b'\n')]);
            }
            if let (Some((s, e)), Some((_, text))) =
                (self.notes_line_range(k), self.update_shown.get(k as usize))
            {
                let w: Vec<u16> = text.encode_utf16().collect();
                out.extend_from_slice(&w[s as usize..e as usize]);
            }
        }
        out
    }

    pub fn update(available: Available, error: Option<String>, in_call: bool) -> Self {
        let mut d = Self::new(Kind::Update, None, crate::composer::Composer::default());
        d.error = error.or_else(|| available.last_error.clone());
        d.in_call = in_call;
        d.update = Some(Box::new(available));
        d
    }

    pub(crate) fn update_title() -> &'static str {
        "A fresh Caper is ready"
    }

    /// "Version 2026.11.19.3 · 1.5 MB": the size sits beside the version it
    /// downloads. No date: the CalVer version already says when it was built.
    pub(crate) fn update_note(&self) -> String {
        let Some(u) = &self.update else {
            return String::new();
        };
        let size = u.download_label().filter(|_| u.can_apply);
        std::iter::once(self.update_version())
            .chain(size)
            .collect::<Vec<_>>()
            .join(" \u{b7} ")
    }

    /// "Version 2026.11.19.3", the note's lead, which opens its commit.
    pub(crate) fn update_version(&self) -> String {
        self.update
            .as_ref()
            .map_or_else(String::new, |u| format!("Version {}", u.version))
    }

    /// A link's hover, eased: 0 at rest, 1 hovered or pressed. It moves
    /// over `--motion-base` with CSS `ease-in-out`, at once under reduced
    /// motion.
    fn release_mix(&self, part: Part) -> f32 {
        let on = self.hover == Some(part) || self.pressed == Some(part);
        let glow = &self.release_glow[usize::from(part == Part::Changes)];
        let (mut p, was, last) = glow.get();
        let now = Instant::now();
        let target = if on { 1.0 } else { 0.0 };
        p = if !crate::files::motion() {
            target
        } else if on != was {
            // A new direction starts from here, not from the last frame drawn.
            p
        } else {
            let step = now.duration_since(last).as_secs_f32() / crate::motion::BASE as f32;
            if on {
                (p + step).min(1.0)
            } else {
                (p - step).max(0.0)
            }
        };
        glow.set((p, on, now));
        // Sixteen steps keep the icon cache's tinted copies few.
        let eased = if p < 0.5 {
            4.0 * p * p * p
        } else {
            1.0 - (2.0 - 2.0 * p).powi(3) / 2.0
        };
        (eased * 16.0).round() / 16.0
    }

    /// Whether a link's hover is still on its way.
    pub(crate) fn release_moving(&self) -> bool {
        self.kind == Kind::Update
            && self.release_glow.iter().any(|glow| {
                let (p, on, _) = glow.get();
                p != if on { 1.0 } else { 0.0 }
            })
    }

    /// "Version 2026.11.19.3 ↗" (`Part::Release`) or "See what changed on
    /// GitHub ↗" (`Part::Changes`), a plain link: muted at rest, brightening
    /// and underlined on hover, as web's release links without their fill.
    pub(crate) fn draw_release(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        r: Rect,
        part: Part,
    ) -> Result<()> {
        let (x, y, w, h) = r;
        let mix = self.release_mix(part);
        let label = match part {
            Part::Changes => caper_client::updates::CHANGES_LABEL.to_owned(),
            _ => self.update_version(),
        };
        let lerp = |a: u32, b: u32, shift: u32| {
            let (a, b) = ((a >> shift) & 0xff, (b >> shift) & 0xff);
            ((a as f32 + (b as f32 - a as f32) * mix).round() as u32) << shift
        };
        let c = lerp(crate::theme::text_muted(), crate::theme::action_hover(), 16)
            | lerp(crate::theme::text_muted(), crate::theme::action_hover(), 8)
            | lerp(crate::theme::text_muted(), crate::theme::action_hover(), 0);
        let alpha = 0.72 + 0.28 * mix;
        let l = g.layout(&crate::gfx::wide(&label), &g.formats.dialog_note, 1e6)?;
        unsafe {
            let brush = dc.CreateSolidColorBrush(&crate::gfx::color(c, alpha), None)?;
            text::draw(dc, &l, x, y, &brush);
            let tw = w - RELEASE_ICON;
            if mix > 0.0 {
                let line = dc.CreateSolidColorBrush(&crate::gfx::color(c, 0.7 * mix), None)?;
                // One underline under the text and its icon, as on every client.
                dc.FillRectangle(&rect(x, y + h - 1.0, x + w, y + h), &line);
            }
            crate::icons::draw(
                dc,
                crate::icons::Icon::ExternalLink,
                rect(
                    x + tw + 4.0,
                    y + (h - 12.0) / 2.0,
                    x + tw + 16.0,
                    y + (h + 12.0) / 2.0,
                ),
                c,
                alpha,
            );
        }
        Ok(())
    }

    /// The update's commit on GitHub, when the updater named it.
    pub(crate) fn update_commit(&self) -> Option<String> {
        let u = self.update.as_ref()?;
        caper_client::updates::commit_url(u.revision.as_deref()?)
    }

    /// Every commit since the installed build, linked under a release
    /// without highlights for anyone curious what changed.
    pub(crate) fn update_changes(&self) -> Option<String> {
        let u = self.update.as_ref()?;
        if !u.highlights.as_ref().is_some_and(Vec::is_empty) {
            return None;
        }
        caper_client::updates::changes_url(
            caper_client::whats_new::REVISION,
            u.revision.as_deref()?,
        )
    }

    pub(crate) fn update_primary(&self) -> &'static str {
        match self.update.as_ref().map(|u| u.can_apply) {
            Some(false) => "Download",
            _ if self.in_call => "Restart and rejoin call",
            _ => "Restart to update",
        }
    }

    /// The body's lines in reading order, as egui shows them: why the last
    /// update failed, then what's new (the stacked highlights, else the
    /// updater's plain notes), then the download size.
    pub(crate) fn update_lines(&self) -> Vec<(Line, String)> {
        let Some(u) = &self.update else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(e) = &self.error {
            out.push((Line::Failed, "The last update didn\u{2019}t finish".into()));
            out.push((
                Line::Body,
                if u.can_apply {
                    "Try again using the button below, or use the installer.".into()
                } else {
                    "Download the installer with the button below.".into()
                },
            ));
            out.push((Line::Body, e.clone()));
        }
        out.push((Line::Heading, "What\u{2019}s new".into()));
        if !u.history_complete {
            out.push((
                Line::Body,
                "Earlier release notes aren\u{2019}t available.".into(),
            ));
        }
        match &u.highlights {
            Some(items) if items.is_empty() => {
                out.push((Line::Body, "Behind-the-scenes fixes this time.".into()));
            }
            Some(items) => {
                for item in items {
                    out.push((Line::Title, item.title.clone()));
                    out.push((Line::Body, item.body.clone()));
                }
            }
            None => {
                out.push((Line::Body, u.notes.clone()));
                out.extend(
                    u.changelog
                        .iter()
                        .flat_map(|entry| entry.notes.lines())
                        .filter(|line| !line.trim().is_empty())
                        .map(|line| (Line::Body, line.to_owned())),
                );
            }
        }
        out
    }

    /// The footer under the notes, for a copy the updater can't replace.
    pub(crate) fn update_footer(&self) -> Option<String> {
        let u = self.update.as_ref()?;
        (!u.can_apply).then(|| "Download the installer to update this copy manually.".into())
    }

    /// Line `k` of the body as laid out (the notes are cut to the window).
    pub fn update_line(&self, k: u8) -> String {
        self.update_shown
            .get(k as usize)
            .map(|(_, s)| s.clone())
            .unwrap_or_default()
    }
}

impl App {
    /// Manual history uses the existing scrolling Settings surface, not a browser.
    pub fn open_highlights(&mut self) {
        self.close_settings();
        self.close_profile();
        self.close_dialog();
        if let Some(live) = &mut self.live {
            live.whats_new.open_history();
            live.load_highlights(true);
        }
        let mut settings = crate::settings::Settings::new(false, None);
        settings.page = crate::settings::Page::WhatsNew;
        self.settings = Some(settings);
        self.clear_hover_under_modal();
        self.settings_changed();
    }

    /// "Update available" (client DIPs), above the account footer while an
    /// update is known, as egui's dock.
    pub fn update_dock_rect(&self) -> Option<Rect> {
        (self.update_dock.is_some() && self.foot_shown()).then_some((
            RAIL_W + 12.0,
            self.h - self.account_h() - DOCK_GAP - DOCK_H,
            self.sidebar_w() - 24.0,
            DOCK_H,
        ))
    }

    /// The dock's height with its gap, for what stacks above it.
    pub fn update_dock_h(&self) -> f32 {
        if self.update_dock.is_some() && self.foot_shown() {
            DOCK_H + DOCK_GAP
        } else {
            0.0
        }
    }

    pub fn on_update_dock(&self, x: f32, y: f32) -> bool {
        self.update_dock_rect()
            .is_some_and(|(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
    }

    /// The dock's tooltip text in egui, as its UI Automation help text.
    pub fn update_dock_help(&self) -> String {
        self.update_dock.as_deref().map_or_else(String::new, |v| {
            format!("Caper {v} is available. Review the update before restarting.")
        })
    }

    /// Draws the dock in the sidebar (sidebar-local DIPs).
    pub fn draw_update_dock(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        let Some((x, y, w, h)) = self.update_dock_rect() else {
            return Ok(());
        };
        let x = x - RAIL_W;
        let r = rect(x, y, x + w, y + h);
        fill_round(dc, r, RADIUS, &g.solid(crate::theme::surface_raised())?);
        if self.update_dock_hover {
            fill_round(dc, r, RADIUS, &g.brushes.hover);
        }
        stroke_round(dc, r, RADIUS, &g.brushes.border);
        let l = crate::overlay::layout(g, "Update available", &g.formats.button, 1e6)?;
        let m = crate::gfx::metrics(&l);
        text::draw(
            dc,
            &l,
            x + (w - m.widthIncludingTrailingWhitespace) / 2.0,
            y + (h - m.height) / 2.0,
            &g.brushes.text,
        );
        // Over the label, so the glint crosses its letters.
        self.draw_update_shine(dc, r)?;
        Ok(())
    }

    /// Whether the shine's sweep may move: Windows animates (reduced
    /// motion is off) and Caper is the window in front, as egui and macOS.
    fn shine_running(&self) -> bool {
        crate::files::motion()
            && unsafe { GetForegroundWindow() } == self.hwnd
            && unsafe { IsWindowVisible(self.hwnd) }.as_bool()
            && !unsafe { IsIconic(self.hwnd) }.as_bool()
    }

    fn shine_visible(&self) -> bool {
        self.navigation_shown()
            && self.settings.is_none()
            && self.viewer.is_none()
            && self.signin.is_none()
    }

    /// The sweep's progress now, while one is passing.
    fn shine_progress(&self) -> Option<f32> {
        let start = self.update_shine?;
        let phase = start.elapsed().as_secs_f32() % SHINE_EVERY;
        // Constant speed: an ease-out spends most of it past the right edge.
        (phase < SHINE_SWEEP && self.shine_running()).then(|| phase / SHINE_SWEEP)
    }

    /// egui's and macOS's UpdateButtonShine: a still prismatic edge (a soft
    /// 4-DIP glow under a 1-DIP line, drawn inside the button) and one
    /// quick light glint every six seconds, clipped to the corners. The
    /// label and hit target never move.
    fn draw_update_shine(&self, dc: &ID2D1DeviceContext, r: D2D_RECT_F) -> Result<()> {
        unsafe {
            let stops: Vec<D2D1_GRADIENT_STOP> = SHINE_COLORS
                .iter()
                .enumerate()
                .map(|(k, c)| D2D1_GRADIENT_STOP {
                    position: k as f32 / (SHINE_COLORS.len() - 1) as f32,
                    color: crate::gfx::color(*c, 1.0),
                })
                .collect();
            let collection = ID2D1RenderTarget::CreateGradientStopCollection(
                dc,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let edge = dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: r.left, Y: 0.0 },
                    endPoint: Vector2 { X: r.right, Y: 0.0 },
                },
                None,
                &collection,
            )?;
            for (width, alpha) in [(4.0_f32, 0.12), (1.0, 0.75)] {
                edge.SetOpacity(alpha);
                let i = width / 2.0;
                dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(r.left + i, r.top + i, r.right - i, r.bottom - i),
                        radiusX: RADIUS - i,
                        radiusY: RADIUS - i,
                    },
                    &edge,
                    width,
                    None,
                );
            }
            let Some(progress) = self.shine_progress() else {
                return Ok(());
            };
            let mask = dc
                .GetFactory()?
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: RADIUS,
                    radiusY: RADIUS,
                })?;
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: r,
                geometricMask: std::mem::ManuallyDrop::new(Some(mask.cast()?)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&params, None);
            drop(std::mem::ManuallyDrop::into_inner(params.geometricMask));
            // A 56-DIP band of white (45% at its middle), tilted 18°,
            // crossing from 80 DIPs before the button to 80 after it.
            let h = r.bottom - r.top;
            let x = r.left - 80.0 + (r.right - r.left + 160.0) * progress;
            let band = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: crate::gfx::color(0xFFFFFF, 0.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: crate::gfx::color(0xFFFFFF, 0.45),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: crate::gfx::color(0xFFFFFF, 0.0),
                },
            ];
            let collection = ID2D1RenderTarget::CreateGradientStopCollection(
                dc,
                &band,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let light = dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: 0.0, Y: 0.0 },
                    endPoint: Vector2 { X: 56.0, Y: 0.0 },
                },
                None,
                &collection,
            )?;
            let mut base = Matrix3x2::default();
            dc.GetTransform(&mut base);
            let tilt = Matrix3x2::rotation(18.0) * Matrix3x2::translation(x, r.top - h) * base;
            dc.SetTransform(&tilt);
            dc.FillRectangle(&rect(0.0, 0.0, 56.0, h * 3.0), &light);
            dc.SetTransform(&base);
            dc.PopLayer();
        }
        Ok(())
    }

    /// Paces the shine: frames while a sweep passes, then a timer for the
    /// next one; while it can't move, a slow check for when it can again.
    pub(crate) fn shine_tick(&mut self) {
        let Some(start) = self
            .update_shine
            .filter(|_| self.update_dock_rect().is_some())
        else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SHINE);
            }
            return;
        };
        let running = self.shine_running();
        let phase = start.elapsed().as_secs_f32() % SHINE_EVERY;
        let sweeping = running && self.shine_visible() && phase < SHINE_SWEEP;
        if sweeping || self.shine_drawn {
            // Each frame of the sweep, and once after it to clear it.
            self.dirty.sidebar = true;
            self.need = true;
        }
        self.shine_drawn = sweeping;
        if !running {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SHINE);
            }
            return;
        }
        let next = if sweeping { 0.033 } else { SHINE_EVERY - phase };
        unsafe {
            SetTimer(
                Some(self.hwnd),
                TIMER_SHINE,
                (next * 1000.0).max(1.0) as u32,
                None,
            );
        }
    }

    /// The dock was clicked: the review opens.
    pub fn open_update_review(&mut self) {
        self.updates.show_available();
        self.poll_updates();
    }

    /// After each wake: the dock follows what the checks found, and the
    /// review opens when one was asked for and nothing else is open.
    pub(crate) fn poll_updates(&mut self) {
        if self
            .settings
            .as_ref()
            .is_some_and(|s| s.snap.updates != Check::new(&self.updates))
        {
            self.settings_changed();
        }
        let known = self.updates.known_available().map(|u| u.version);
        if known != self.update_dock {
            self.update_shine = known.as_ref().map(|_| std::time::Instant::now());
            self.update_dock = known;
            self.shine_tick();
            self.dirty.sidebar = true;
            self.events |= EV_SCREEN;
            self.need = true;
        }
        if self.dialog.is_some()
            || self.signin.is_some()
            || self.viewer.is_some()
            || self.settings.is_some()
            || self.share_picker.is_some()
        {
            return;
        }
        if let Some(available) = self.updates.available() {
            let in_call = self
                .live
                .as_ref()
                .is_some_and(|l| !matches!(l.voice.state.phase, Phase::Idle));
            let d = Dialog::update(available, self.updates.error.clone(), in_call);
            self.open_dialog(d);
        }
    }

    /// Restart to update (or Download, for a copy the updater can't
    /// replace), and Later.
    pub(crate) fn update_activate(&mut self, part: Part) {
        match part {
            Part::Primary => {
                let can_apply = self
                    .dialog
                    .as_ref()
                    .and_then(|d| d.update.as_ref())
                    .is_some_and(|u| u.can_apply);
                let in_front = unsafe { GetForegroundWindow() } == self.hwnd;
                if !can_apply {
                    crate::open_link(DOWNLOAD_URL);
                } else if self.updates.apply(in_front, None) {
                    // Windows keeps a background process, such as the
                    // updater's reopened Caper, from taking the foreground
                    // unless the app in front allows it. Input elsewhere
                    // meanwhile takes the permission back.
                    if in_front {
                        // SAFETY: a plain call with no pointers.
                        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                    }
                    // The reopened Caper joins the call this leaves.
                    if let Some(live) = &mut self.live {
                        live.save_rejoin();
                    }
                    // The updater waits for this process to exit.
                    self.quit = true;
                    self.need = true;
                } else if let Some(d) = &mut self.dialog {
                    d.error = self.updates.error.clone();
                    self.dialog_changed();
                }
            }
            Part::Release => {
                if let Some(url) = self.dialog.as_ref().and_then(|d| d.update_commit()) {
                    crate::open_link(&url);
                }
            }
            Part::Changes => {
                if let Some(url) = self.dialog.as_ref().and_then(|d| d.update_changes()) {
                    crate::open_link(&url);
                }
            }
            Part::Cancel | Part::Close => self.dismiss_dialog(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caper_client::updates::Highlight;

    #[test]
    fn history_retries_and_shows_only_highlights_newest_first() {
        let mut history = History {
            loading: true,
            ..History::default()
        };
        history.finish(&Err("offline".into()));
        assert!(!history.loading);
        assert_eq!(history.error.as_deref(), Some("offline"));
        let revision = format!("{:040x}", 4);
        let payload = serde_json::json!({
            "schema": 1, "platform": "windows", "revision": revision, "sequence": 4,
            "releases": ([1, 2, 4].map(|n| serde_json::json!({
                "sequence": n, "revision": format!("{n:040x}"),
                "publishedAt": "2026-11-09T10:00:00Z",
                "highlights": if n == 2 { vec![] } else { vec![serde_json::json!({"title": format!("Release {n}"), "body": "Shipped."})] }
            })))
        });
        let result = caper_client::whats_new::Snapshot::decode(
            &serde_json::to_vec(&payload).unwrap(),
            "windows",
            &revision,
        );
        history.loading = true;
        history.finish(&result);
        assert!(!history.loading);
        assert_eq!(history.error, None);
        assert_eq!(
            history
                .releases
                .iter()
                .map(|r| r.highlights[0].0.as_str())
                .collect::<Vec<_>>(),
            ["Release 4", "Release 1"]
        );
        assert!(history.releases.iter().all(|r| r.label.is_some()));
    }

    fn release() -> Available {
        Available {
            version: "0.1.90".into(),
            notes: "Release notes".into(),
            changelog: Vec::new(),
            history_complete: true,
            highlights: Some(vec![Highlight {
                title: "Faster scrolling".into(),
                body: "Long channels scroll smoothly.".into(),
            }]),
            released: Some("2026-11-09".into()),
            revision: Some("4".repeat(40)),
            sequence: None,
            last_error: None,
            can_apply: true,
            download_size: Some(1_500_000),
        }
    }

    #[test]
    fn the_review_reads_as_egui_s() {
        let d = Dialog::update(release(), None, false);
        assert_eq!(d.title(), "A fresh Caper is ready");
        assert_eq!(d.note(), "Version 0.1.90 \u{b7} 1.5 MB");
        assert_eq!(
            d.update_commit(),
            Some(format!(
                "https://github.com/joswayski/caper/commit/{}",
                "4".repeat(40)
            ))
        );
        assert_eq!(d.primary_label(), "Restart to update");
        assert_eq!(d.cancel_label(), "Later");
        assert_eq!(
            d.update_lines(),
            vec![
                (Line::Heading, "What\u{2019}s new".into()),
                (Line::Title, "Faster scrolling".into()),
                (Line::Body, "Long channels scroll smoothly.".into()),
            ]
        );
        assert_eq!(d.update_footer(), None);
        // In a call it says it will rejoin; a copy it can't replace downloads.
        assert_eq!(
            Dialog::update(release(), None, true).primary_label(),
            "Restart and rejoin call"
        );
        let manual = Available {
            can_apply: false,
            ..release()
        };
        let d = Dialog::update(manual, Some("Access denied".into()), false);
        assert_eq!(d.primary_label(), "Download");
        // The installer's size isn't the update's, so the note leaves it out.
        assert_eq!(d.note(), "Version 0.1.90");
        assert_eq!(
            d.update_lines()[..3],
            [
                (Line::Failed, "The last update didn\u{2019}t finish".into()),
                (
                    Line::Body,
                    "Download the installer with the button below.".into()
                ),
                (Line::Body, "Access denied".into()),
            ]
        );
        assert_eq!(
            d.update_footer().as_deref(),
            Some("Download the installer to update this copy manually.")
        );
    }
}
