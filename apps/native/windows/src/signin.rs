//! The signed-out screens, as the egui client draws them: "Loading your
//! spaces…" while a stored session is restored, then the email step
//! ("Welcome to Caper") and the emailed-code step ("Check your email."),
//! with the API's resend limits and attempt counts.
use crate::composer::Composer;
use crate::gfx::{Gfx, fill_round, rect, stroke_round, wide};
use caper_client::sign_in::{
    CodeChallenge, MAX_RESENDS, RESEND_COOLDOWN, clean_sign_in_code, limit_hint, limit_wait,
    resend_countdown, resend_wait_for,
};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

const MAX_W: f32 = 440.0;
const MARGIN: f32 = 20.0;
const TOP: f32 = 100.0;
pub const WORDMARK: (f32, f32) = (132.0, 35.0);
/// The caper dot ending the wordmark (web's `.wordmark-character`: left
/// 86.756238%, top 32.971014%, 12.667946% of the width square), and the
/// square around its centre that opens the Caper Clicker.
const DOT: (f32, f32, f32) = (0.867_562_4, 0.329_710_1, 0.126_679_5);
const DOT_HIT: f32 = 30.0;
const FIELD_H: f32 = 52.0;
const FIELD_INSET: f32 = 14.0;
const ACTION_H: f32 = 58.0;

/// The interactive parts of the form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// The heading (not interactive).
    Title,
    Field,
    /// The error or status line under the field (not interactive).
    Message,
    Primary,
    OtherEmail,
    Resend,
    /// The wordmark's caper dot: opens the Caper Clicker.
    Clicker,
}

/// What the form asks the worker for.
pub enum Request {
    Code(String),
    Verify { challenge: String, code: String },
}

pub type Rect = (f32, f32, f32, f32);

pub struct SignIn {
    /// Restoring a stored session: only the wordmark and a spinner.
    pub restoring: bool,
    pub email: Composer,
    pub code: Composer,
    pub challenge: Option<String>,
    pub loading: bool,
    resending: bool,
    pub error: Option<String>,
    /// The field changed since `error` arrived: it stays in place, dimmed,
    /// until the next result replaces it, so the form never jumps.
    pub error_stale: bool,
    status: Option<&'static str>,
    attempts_remaining: Option<u64>,
    resends_remaining: u8,
    sent_at: Option<Instant>,
    resend_cooldown: Duration,
    pub hover: Option<Part>,
    pub pressed: Option<Part>,
    /// Hit rectangles of the last draw, in client DIPs.
    parts: Vec<(Part, Rect, bool)>,
    /// Client DIP origin of the field's text layout (after horizontal scroll).
    pub field_origin: (f32, f32),
    field_scroll: f32,
    pub squishy: caper_client::squishy::SquishyCaper,
    squishy_last: Instant,
    squish_batcher: caper_client::squishy::SquishBatcher,
    pub mascot_rect: Rect,
    /// Signed in, but the account could not be opened (shown while restoring).
    pub failure: Option<String>,
    wordmark: Option<ID2D1SvgDocument>,
}

fn contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn layout(
    g: &Gfx,
    text: &str,
    format: &IDWriteTextFormat,
    width: f32,
) -> Result<IDWriteTextLayout> {
    g.layout(&wide(text), format, width)
}

fn height(l: &IDWriteTextLayout) -> f32 {
    crate::gfx::metrics(l).height
}

fn text_width(l: &IDWriteTextLayout) -> f32 {
    crate::gfx::metrics(l).widthIncludingTrailingWhitespace
}

impl SignIn {
    pub fn new() -> Self {
        Self {
            restoring: true,
            email: Composer::default(),
            code: Composer::default(),
            challenge: None,
            loading: false,
            resending: false,
            error: None,
            error_stale: false,
            status: None,
            attempts_remaining: None,
            resends_remaining: MAX_RESENDS,
            sent_at: None,
            resend_cooldown: RESEND_COOLDOWN,
            hover: None,
            pressed: None,
            parts: Vec::new(),
            field_origin: (0.0, 0.0),
            field_scroll: 0.0,
            squishy: caper_client::squishy::SquishyCaper::loading(false),
            squishy_last: Instant::now(),
            squish_batcher: caper_client::squishy::SquishBatcher::default(),
            mascot_rect: (0.0, 0.0, 0.0, 0.0),
            failure: None,
            wordmark: None,
        }
    }

    pub fn step_squishy(&mut self, motion_enabled: bool) -> Option<(u32, u32)> {
        let now = Instant::now();
        let dt = now.duration_since(self.squishy_last).as_secs_f32();
        self.squishy_last = now;
        self.squishy.set_reduced_motion(!motion_enabled);
        self.squishy.set_error(self.failure.is_some());
        self.squishy.step(dt);
        self.squish_batcher.tick(dt)
    }

    pub fn take_pending_squishes(&mut self) -> Option<(u32, u32)> {
        self.squish_batcher.take()
    }

    pub fn squishy_hit(&self, x: f32, y: f32) -> bool {
        self.restoring && contains(self.mascot_rect, x, y)
    }

    pub fn squishy_down(&mut self, x: f32, y: f32) -> bool {
        if !self.squishy_hit(x, y) {
            return false;
        }
        let (nx, ny) = crate::squishy::to_normalized(x, y, self.mascot_rect);
        self.squishy.press(nx, ny);
        caper_client::voice::play_squishy_sound(
            caper_client::squishy::SquishySound::Squish,
            self.squishy.pokes,
        );
        true
    }

    pub fn squishy_move(&mut self, x: f32, y: f32) {
        if !self.restoring {
            return;
        }
        let (nx, ny) = crate::squishy::to_normalized(x, y, self.mascot_rect);
        self.squishy.move_pointer(nx, ny);
    }

    pub fn squishy_up(&mut self) -> (bool, Option<(u32, u32)>) {
        if !self.squishy.pressed {
            return (false, None);
        }
        let flung = self.squishy.release();
        // A squish counts when it is let go, so a press-and-drag is one squish.
        let batch = self.squish_batcher.record(1, u32::from(flung));
        caper_client::voice::play_squishy_sound(
            caper_client::squishy::SquishySound::for_release(self.squishy.mood),
            self.squishy.pokes,
        );
        (true, batch)
    }

    pub fn squishy_leave(&mut self) {
        self.squishy.leave_pointer();
    }

    pub fn clear_wordmark(&mut self) {
        self.wordmark = None;
    }

    pub fn field(&self) -> &Composer {
        if self.challenge.is_some() {
            &self.code
        } else {
            &self.email
        }
    }

    pub fn field_mut(&mut self) -> &mut Composer {
        if self.challenge.is_some() {
            &mut self.code
        } else {
            &mut self.email
        }
    }

    fn email_text(&self) -> String {
        String::from_utf16_lossy(&self.email.text).trim().to_owned()
    }

    fn code_text(&self) -> String {
        String::from_utf16_lossy(&self.code.text)
    }

    fn exhausted(&self) -> bool {
        self.attempts_remaining == Some(0)
    }

    /// The field takes edits: not while a request runs (it stays focused,
    /// read-only, as on web) nor once the code's attempts are used up.
    pub fn editable(&self) -> bool {
        !self.restoring && !self.loading && !(self.challenge.is_some() && self.exhausted())
    }

    fn primary_enabled(&self) -> bool {
        if self.loading {
            return false;
        }
        match &self.challenge {
            None => self.email_text().contains('@'),
            Some(_) if self.exhausted() => true,
            Some(_) => self.code_text().len() == 6,
        }
    }

    /// A new code may be requested: resends remain, or the server's wait
    /// after the last one has ended (then the server decides).
    fn resends_left(&self) -> bool {
        self.limit_wait().is_none()
    }

    /// While no resends remain, the wait until the server allows another
    /// code; the new-code actions give way to the spam-folder hint.
    pub fn limit_wait(&self) -> Option<Duration> {
        self.challenge.as_ref()?;
        self.sent_at.and_then(|sent| {
            limit_wait(self.resends_remaining, self.resend_cooldown, sent.elapsed())
        })
    }

    /// Time until "Resend code" is available, while it counts down.
    pub fn resend_wait(&self) -> Option<Duration> {
        if self.challenge.is_none()
            || self.exhausted()
            || self.resends_remaining == 0
            || self.loading
        {
            return None;
        }
        self.sent_at
            .and_then(|sent| resend_wait_for(self.resend_cooldown, sent.elapsed()))
    }

    /// When the countdown's label or the limit hint next changes.
    pub fn next_tick(&self) -> Option<Duration> {
        self.resend_wait()
            .map(|wait| resend_countdown(wait).1)
            .or_else(|| self.limit_wait().map(|wait| limit_hint(wait).1))
    }

    /// After the field's text changed: clean a code, dim the error.
    pub fn edited(&mut self) {
        if self.challenge.is_some() {
            let mut code = self.code_text();
            let before = code.clone();
            clean_sign_in_code(&mut code);
            if code != before {
                self.code.text = wide(&code);
                self.code.caret = self.code.caret.min(self.code.text.len());
                self.code.anchor = self.code.caret;
            }
        }
        self.error_stale = true;
    }

    /// Enter in the field: the primary action when it is enabled.
    pub fn submit(&mut self) -> Option<Request> {
        if self.primary_enabled() && !self.exhausted() {
            self.activate(Part::Primary)
        } else {
            None
        }
    }

    pub fn activate(&mut self, part: Part) -> Option<Request> {
        if self.restoring || self.loading {
            return None;
        }
        match part {
            // The app opens the clicker (`App::signin_activate`).
            Part::Title | Part::Message | Part::Field | Part::Clicker => None,
            Part::Primary if !self.primary_enabled() => None,
            Part::Primary => match self.challenge.clone() {
                None => {
                    self.loading = true;
                    Some(Request::Code(self.email_text()))
                }
                Some(_) if self.exhausted() => {
                    if !self.resends_left() {
                        return None;
                    }
                    self.code = Composer::default();
                    self.resend()
                }
                Some(challenge) => {
                    self.loading = true;
                    Some(Request::Verify {
                        challenge,
                        code: self.code_text(),
                    })
                }
            },
            Part::OtherEmail => {
                self.challenge = None;
                self.code = Composer::default();
                self.error = None;
                self.error_stale = false;
                self.attempts_remaining = None;
                self.sent_at = None;
                self.resend_cooldown = RESEND_COOLDOWN;
                self.resends_remaining = MAX_RESENDS;
                self.resending = false;
                self.status = None;
                None
            }
            Part::Resend if self.resend_wait().is_some() || !self.resends_left() => None,
            Part::Resend => self.resend(),
        }
    }

    /// Requests another code for the same email; `code_requested` counts it.
    fn resend(&mut self) -> Option<Request> {
        self.loading = true;
        self.resending = true;
        Some(Request::Code(self.email_text()))
    }

    pub fn code_requested(&mut self, result: std::result::Result<CodeChallenge, String>) {
        self.loading = false;
        let resend = std::mem::take(&mut self.resending);
        self.error_stale = false;
        match result {
            Ok(challenge) => {
                let cooldown = challenge.resend_cooldown();
                let resends_remaining =
                    challenge.next_resends_remaining(self.resends_remaining, resend);
                let status = challenge.status_notice(resend, resends_remaining);
                self.challenge = Some(challenge.challenge_id);
                self.code = Composer::default();
                self.attempts_remaining = None;
                self.sent_at = Some(Instant::now());
                self.resend_cooldown = cooldown;
                self.resends_remaining = resends_remaining;
                self.status = status;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn verify_failed(&mut self, error: String, attempts_remaining: Option<u64>) {
        self.loading = false;
        self.attempts_remaining = attempts_remaining;
        self.error = Some(error);
        self.error_stale = false;
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        self.parts
            .iter()
            .find(|(_, r, enabled)| *enabled && contains(*r, x, y))
            .map(|(p, _, _)| *p)
    }

    /// The parts on screen, in reading order.
    pub fn parts(&self) -> impl Iterator<Item = Part> + '_ {
        self.parts.iter().map(|(p, _, _)| *p)
    }

    pub fn part_rect(&self, part: Part) -> Option<(Rect, bool)> {
        self.parts
            .iter()
            .find(|(p, _, _)| *p == part)
            .map(|(_, r, e)| (*r, *e))
    }

    /// The screen's text for UI Automation names.
    pub fn title(&self) -> &'static str {
        if self.challenge.is_some() {
            "Check your email."
        } else {
            "Welcome to Caper"
        }
    }

    pub fn field_name(&self) -> &'static str {
        if self.challenge.is_some() {
            "Sign-in code"
        } else {
            "Email address"
        }
    }

    pub fn primary_label(&self) -> &'static str {
        match (&self.challenge, self.loading) {
            (None, true) => "Sending…",
            (None, false) => "Email me a code",
            (Some(_), true) if self.resending || self.exhausted() => "Sending…",
            (Some(_), true) => "Checking…",
            (Some(_), false) if self.exhausted() => "Email me a new code",
            (Some(_), false) => "Continue",
        }
    }

    pub fn resend_label(&self) -> String {
        if self.loading && self.resending {
            "Sending…".to_owned()
        } else if let Some(wait) = self.resend_wait() {
            resend_countdown(wait).0
        } else {
            "Resend code".to_owned()
        }
    }

    pub fn message(&self) -> Option<&str> {
        if self.restoring {
            return Some(self.failure.as_deref().unwrap_or("Loading your spaces…"));
        }
        self.error.as_deref().or(self.status)
    }

    /// Lays out the field's text (single line, 16px).
    pub fn relayout_field(&mut self, g: &Gfx, window_w: f32) -> Result<()> {
        let w = self.column(window_w).1;
        let inner = w - 2.0 * FIELD_INSET;
        self.field_mut()
            .relayout_with(g, &g.formats.field, 16.0, inner)?;
        Ok(())
    }

    /// Column x and width for a window `w` DIPs wide.
    fn column(&self, w: f32) -> (f32, f32) {
        let width = (w - 2.0 * MARGIN).clamp(1.0, MAX_W);
        ((w - width) / 2.0, width)
    }

    /// Draws the whole screen into a `w`×`h` DIP surface and records the
    /// hit rectangles.
    pub fn draw(&mut self, g: &Gfx, dc: &ID2D1DeviceContext, w: f32, h: f32) -> Result<()> {
        unsafe {
            dc.Clear(Some(&crate::gfx::color(crate::theme::blackout(), 1.0)));
        }
        if self.wordmark.is_none() {
            self.wordmark = Some(g.wordmark(WORDMARK.0, WORDMARK.1)?);
        }
        self.parts.clear();
        if self.restoring {
            return self.draw_restoring(g, dc, w, h);
        }
        self.relayout_field(g, w)?;
        let (x0, width) = self.column(w);
        let mut y = TOP;
        self.draw_wordmark(dc, x0, y)?;
        let (cx, cy) = (
            x0 + WORDMARK.0 * (DOT.0 + DOT.2 / 2.0),
            y + WORDMARK.1 * DOT.1 + WORDMARK.0 * DOT.2 / 2.0,
        );
        let half = DOT_HIT / 2.0;
        self.parts.push((
            Part::Clicker,
            (cx - half, cy - half, DOT_HIT, DOT_HIT),
            true,
        ));
        y += WORDMARK.1 + 58.0;
        let code_step = self.challenge.is_some();
        let title = layout(g, self.title(), &g.formats.title, width)?;
        self.parts
            .push((Part::Title, (x0, y, width, height(&title)), false));
        y = self.text(dc, &title, x0, y, &g.brushes.text) + 4.0;
        let subtitle = if code_step {
            format!(
                "We sent a 6-character code to {}. It expires in 10 minutes.",
                self.email_text()
            )
        } else {
            "Enter your email to sign in or create an account.".to_owned()
        };
        let subtitle = layout(g, &subtitle, &g.formats.body, width)?;
        y = self.text(dc, &subtitle, x0, y, &g.brushes.muted) + 20.0;
        let label = layout(g, self.field_name(), &g.formats.label, width)?;
        y = self.text(dc, &label, x0, y, &g.brushes.text) + 8.0;
        let field = (x0, y, width, FIELD_H);
        let editable_field = !(code_step && self.exhausted());
        self.draw_field(g, dc, field, editable_field)?;
        self.parts.push((Part::Field, field, editable_field));
        y += FIELD_H;
        let before = y + 12.0;
        if let Some(error) = &self.error {
            y = self.error_frame(g, dc, error, x0, y + 12.0, width)?;
        } else if let Some(status) = self.status.filter(|_| code_step) {
            let l = layout(g, status, &g.formats.note, width)?;
            y = self.text(dc, &l, x0, y + 12.0, &g.brushes.muted);
        }
        if y > before {
            self.parts
                .push((Part::Message, (x0, before, width, y - before), false));
        }
        if code_step && self.attempts_remaining == Some(1) {
            let l = layout(
                g,
                "One try left \u{2014} double-check your code before continuing.",
                &g.formats.label,
                width,
            )?;
            y = self.text(dc, &l, x0, y + 8.0, &g.brushes.text);
        }
        y += 12.0;
        let show_primary = !(code_step && self.exhausted() && !self.resends_left());
        if show_primary {
            let idle = match (&self.challenge, self.exhausted()) {
                (None, _) => "Email me a code",
                (Some(_), true) => "Email me a new code",
                (Some(_), false) => "Continue",
            };
            let idle_w = width_of(g, idle)? + 84.0;
            let bw = if code_step {
                idle_w.max(200.0).min(width)
            } else {
                idle_w.min(width)
            };
            let r = (x0 + width - bw, y, bw, ACTION_H);
            let enabled = self.primary_enabled();
            self.draw_action(g, dc, r, enabled)?;
            self.parts.push((Part::Primary, r, enabled));
            y += ACTION_H;
        }
        if code_step {
            y += 10.0;
            let mut x = x0;
            let other = layout(g, "Use a different email", &g.formats.link_small, width)?;
            let r = (x, y, text_width(&other), height(&other));
            self.link(g, dc, &other, r, !self.loading, Part::OtherEmail)?;
            self.parts.push((Part::OtherEmail, r, !self.loading));
            x += r.2 + 16.0;
            if !self.exhausted() && self.resends_left() {
                let label = self.resend_label();
                let l = layout(g, &label, &g.formats.link_small, width)?;
                let enabled = !self.loading && self.resend_wait().is_none();
                let r = (x, y, text_width(&l), height(&l));
                self.link(g, dc, &l, r, enabled, Part::Resend)?;
                self.parts.push((Part::Resend, r, enabled));
            }
            y += r.3;
            if let Some(wait) = self.limit_wait() {
                let l = layout(g, &limit_hint(wait).0, &g.formats.link_small, width)?;
                unsafe { l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)? };
                self.text(dc, &l, x0, y + 8.0, &g.brushes.muted);
            }
        }
        Ok(())
    }

    fn draw_restoring(&mut self, g: &Gfx, dc: &ID2D1DeviceContext, w: f32, h: f32) -> Result<()> {
        let text = self.failure.as_deref().unwrap_or("Loading your spaces…");
        let note = layout(g, text, &g.formats.link_small, (w - 2.0 * MARGIN).max(1.0))?;
        let all = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: u32::MAX,
        };
        unsafe { note.SetFontSize(12.0, all)? };
        let note_h = height(&note);
        let mascot_size = crate::squishy::SIZE;
        let sub_h = 18.0;
        let total = WORDMARK.1 + 10.0 + mascot_size + 10.0 + note_h + 6.0 + sub_h;
        let mut y = ((h - total) / 2.0).max(0.0);
        self.draw_wordmark(dc, (w - WORDMARK.0) / 2.0, y)?;
        y += WORDMARK.1 + 10.0;

        let mascot_rect = ((w - mascot_size) / 2.0, y, mascot_size, mascot_size);
        self.mascot_rect = mascot_rect;
        crate::squishy::draw(g, dc, mascot_rect, &self.squishy)?;

        if let Some(callout) = &self.squishy.callout {
            let progress = (callout.age / callout.max_age).clamp(0.0, 1.0);
            let alpha = (1.0 - progress.powf(1.8)).clamp(0.0, 1.0);
            if alpha > 0.01 {
                let l = layout(g, callout.text, &g.formats.label, mascot_size)?;
                let cw = text_width(&l);
                let scale = mascot_size / 200.0;
                let radius = 52.0 * scale;
                let cx = mascot_rect.0 + mascot_size / 2.0 + callout.x * radius - cw / 2.0;
                let cy = mascot_rect.1 + mascot_size / 2.0 + 4.0 * scale + callout.y * radius
                    - progress * 24.0 * scale;
                let brush = unsafe {
                    dc.CreateSolidColorBrush(&crate::gfx::color(crate::theme::text(), alpha), None)?
                };
                self.text(dc, &l, cx, cy, &brush);
            }
        }

        y += mascot_size + 10.0;
        let (nw, nh) = (text_width(&note), height(&note));
        let x = (w - nw) / 2.0;
        self.parts.push((Part::Message, (x, y, nw, nh), false));
        let brush = if self.failure.is_some() {
            &g.brushes.error
        } else {
            &g.brushes.muted
        };
        y = self.text(dc, &note, x, y, brush) + 6.0;

        if self.failure.is_none() {
            let sub_caption = self.squishy.sub_caption();
            let hint_alpha = self.squishy.hint_opacity();
            let (sub_text, sub_alpha, accent) = if let Some(caption) = sub_caption.as_deref() {
                (caption, 1.0, true)
            } else {
                ("psst — squish me", hint_alpha, false)
            };
            if sub_alpha > 0.01 {
                let sub_l = layout(
                    g,
                    sub_text,
                    &g.formats.link_small,
                    (w - 2.0 * MARGIN).max(1.0),
                )?;
                unsafe { sub_l.SetFontSize(12.0, all)? };
                let sx = (w - text_width(&sub_l)) / 2.0;
                let color_hex = if accent {
                    crate::theme::terracotta_bright()
                } else {
                    crate::theme::text_muted()
                };
                let sub_brush = unsafe {
                    dc.CreateSolidColorBrush(&crate::gfx::color(color_hex, sub_alpha), None)?
                };
                self.text(dc, &sub_l, sx, y, &sub_brush);
            }
        }
        Ok(())
    }

    fn draw_wordmark(&self, dc: &ID2D1DeviceContext, x: f32, y: f32) -> Result<()> {
        let Some(doc) = &self.wordmark else {
            return Ok(());
        };
        unsafe {
            let dc5: ID2D1DeviceContext5 = dc.cast()?;
            let mut before = Matrix3x2::default();
            dc.GetTransform(&mut before);
            dc.SetTransform(&(Matrix3x2::translation(x, y) * before));
            dc5.DrawSvgDocument(doc);
            dc.SetTransform(&before);
        }
        Ok(())
    }

    /// Draws `l` at (x, y); returns the y below it.
    fn text(
        &self,
        dc: &ID2D1DeviceContext,
        l: &IDWriteTextLayout,
        x: f32,
        y: f32,
        brush: &ID2D1SolidColorBrush,
    ) -> f32 {
        crate::text::draw(dc, l, x, y, brush);
        y + height(l)
    }

    fn draw_field(
        &mut self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        r: Rect,
        enabled: bool,
    ) -> Result<()> {
        let focused = self.field().focused;
        let hovered = self.hover == Some(Part::Field);
        let stroke = if focused {
            g.solid(crate::theme::terracotta())?
        } else if hovered && enabled {
            g.solid(crate::theme::terracotta_bright())?
        } else {
            g.brushes.border.clone()
        };
        let (x, y, w, h) = r;
        let inner = w - 2.0 * FIELD_INSET;
        let field = self.field();
        let (cx, _, _) = field.caret_pos(field.display_caret());
        let mut scroll = self.field_scroll;
        if cx - scroll > inner - 2.0 {
            scroll = cx - inner + 2.0;
        } else if cx < scroll {
            scroll = cx;
        }
        let text_w = field.layout.as_ref().map_or(0.0, text_width);
        scroll = scroll.clamp(0.0, (text_w - inner + 2.0).max(0.0));
        self.field_scroll = scroll;
        let oy = y + (h - self.field().text_h) / 2.0;
        let ox = x + FIELD_INSET - scroll;
        self.field_origin = (ox, oy);
        let field = self.field();
        let placeholder = if self.challenge.is_some() {
            "e.g. ABC234"
        } else {
            "you@example.com"
        };
        let hint = if field.text.is_empty() && field.comp.is_empty() {
            Some(layout(g, placeholder, &g.formats.field, inner)?)
        } else {
            None
        };
        unsafe {
            let body = rect(x, y, x + w, y + h);
            fill_round(dc, body, crate::theme::RADIUS, &g.brushes.composer);
            stroke_round(dc, body, crate::theme::RADIUS, &stroke);
            dc.PushAxisAlignedClip(
                &rect(
                    x + FIELD_INSET - 1.0,
                    y + 1.0,
                    x + w - FIELD_INSET + 2.0,
                    y + h - 1.0,
                ),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            field.draw_text(g, dc, ox, oy, hint.as_ref().map(|l| (l, &g.brushes.hint)));
            dc.PopAxisAlignedClip();
        }
        Ok(())
    }

    fn error_frame(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        error: &str,
        x: f32,
        y: f32,
        width: f32,
    ) -> Result<f32> {
        // Outdated or awaiting a new result: dimmed in place.
        let alpha = if self.error_stale || self.loading {
            0.55
        } else {
            1.0
        };
        let fw = width.min(414.0);
        let l = layout(g, error, &g.formats.error, fw - 24.0)?;
        let fh = height(&l) + 28.0;
        let p = crate::theme::palette();
        let (border, text) = unsafe {
            (
                dc.CreateSolidColorBrush(&crate::gfx::color(p.error, alpha), None)?,
                dc.CreateSolidColorBrush(&crate::gfx::color(p.error, alpha), None)?,
            )
        };
        stroke_round(
            dc,
            rect(x, y, x + fw, y + fh),
            crate::theme::RADIUS_ITEM,
            &border,
        );
        crate::text::draw(dc, &l, x + 12.0, y + 14.0, &text);
        Ok(y + fh)
    }

    fn draw_action(&self, g: &Gfx, dc: &ID2D1DeviceContext, r: Rect, enabled: bool) -> Result<()> {
        let p = crate::theme::palette();
        let (fill, border, label) = if !enabled {
            (p.surface_raised, p.border, p.text_muted)
        } else if self.pressed == Some(Part::Primary) && self.hover == Some(Part::Primary) {
            (p.action_press, p.action_press, p.on_action)
        } else if self.hover == Some(Part::Primary) {
            (p.action_hover, p.action_hover, p.on_action)
        } else {
            (p.action, p.action, p.on_action)
        };
        let (x, y, w, h) = r;
        let label_brush = g.solid(label)?;
        unsafe {
            let body = rect(x, y, x + w, y + h);
            fill_round(dc, body, crate::theme::RADIUS, &g.solid(fill)?);
            stroke_round(dc, body, crate::theme::RADIUS, &g.solid(border)?);
            let l = layout(g, self.primary_label(), &g.formats.action, w)?;
            crate::text::draw(dc, &l, x + 21.0, y + (h - height(&l)) / 2.0, &label_brush);
            let (cx, cy) = (x + w - 22.0, y + h / 2.0);
            let p = |px: f32, py: f32| Vector2 { X: px, Y: py };
            for (a, b) in [
                (p(cx - 9.0, cy), p(cx + 7.0, cy)),
                (p(cx + 2.0, cy - 5.0), p(cx + 7.0, cy)),
                (p(cx + 2.0, cy + 5.0), p(cx + 7.0, cy)),
            ] {
                dc.DrawLine(a, b, &label_brush, 1.5, None);
            }
        }
        Ok(())
    }

    fn link(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        l: &IDWriteTextLayout,
        r: Rect,
        enabled: bool,
        part: Part,
    ) -> Result<()> {
        let brush = if !enabled {
            unsafe {
                dc.CreateSolidColorBrush(&crate::gfx::color(crate::theme::text_muted(), 0.5), None)?
            }
        } else if self.hover == Some(part) {
            g.brushes.text.clone()
        } else {
            g.brushes.muted.clone()
        };
        crate::text::draw(dc, l, r.0, r.1, &brush);
        Ok(())
    }
}

fn width_of(g: &Gfx, text: &str) -> Result<f32> {
    Ok(text_width(&layout(g, text, &g.formats.action, 1e6)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn challenged() -> SignIn {
        let mut s = SignIn::new();
        s.restoring = false;
        s.email.text = wide("me@example.com");
        assert!(
            matches!(s.activate(Part::Primary), Some(Request::Code(e)) if e == "me@example.com")
        );
        s.code_requested(Ok(CodeChallenge::fresh("challenge")));
        s
    }

    #[test]
    fn resends_are_limited_and_counted_only_when_a_code_arrives() {
        let mut s = challenged();
        // The cooldown blocks the first resend.
        assert!(s.activate(Part::Resend).is_none());
        for sent in 1..=MAX_RESENDS {
            s.sent_at = Some(Instant::now() - RESEND_COOLDOWN);
            assert!(matches!(s.activate(Part::Resend), Some(Request::Code(_))));
            assert_eq!(s.primary_label(), "Sending…");
            s.code_requested(Ok(CodeChallenge::fresh(format!("challenge-{sent}"))));
            assert_eq!(s.resends_remaining, MAX_RESENDS - sent);
            assert_eq!(
                s.challenge.as_deref(),
                Some(format!("challenge-{sent}").as_str())
            );
        }
        s.sent_at = Some(Instant::now());
        assert!(s.activate(Part::Resend).is_none(), "no third resend yet");
        assert!(s.limit_wait().is_some());
        // Once the wait ends the server decides again.
        s.sent_at = Some(Instant::now() - RESEND_COOLDOWN);
        assert!(s.limit_wait().is_none());
        assert!(matches!(s.activate(Part::Resend), Some(Request::Code(_))));
    }

    #[test]
    fn limited_resends_wait_for_the_server_and_hide_new_code_actions() {
        let mut s = challenged();
        s.code_requested(Ok(CodeChallenge {
            challenge_id: "last".into(),
            resend_after_seconds: Some(4 * 3600 + 12 * 60),
            resends_remaining: Some(0),
            reused: false,
        }));
        assert_eq!(
            s.limit_wait().map(|wait| limit_hint(wait).0).as_deref(),
            Some(
                "Still didn\u{2019}t get it? Check your spam folder. You can request a new code in 4h 12m."
            )
        );
        assert!(s.resend_wait().is_none());
        assert!(s.next_tick().is_some());
        assert!(s.activate(Part::Resend).is_none());
        s.verify_failed("Wrong code".into(), Some(0));
        assert!(
            s.activate(Part::Primary).is_none(),
            "no new code while waiting"
        );
        s.sent_at = Some(Instant::now() - Duration::from_secs(4 * 3600 + 12 * 60));
        assert!(s.limit_wait().is_none());
        assert_eq!(s.primary_label(), "Email me a new code");
        assert!(matches!(s.activate(Part::Primary), Some(Request::Code(_))));
    }

    #[test]
    fn a_refused_code_request_stays_on_the_email_step() {
        let mut s = SignIn::new();
        s.restoring = false;
        s.email.text = wide("me@example.com");
        assert!(matches!(s.activate(Part::Primary), Some(Request::Code(_))));
        s.code_requested(Err("Too many codes requested. Try again in 12:34.".into()));
        assert!(s.challenge.is_none());
        assert_eq!(s.title(), "Welcome to Caper");
        assert_eq!(
            s.message(),
            Some("Too many codes requested. Try again in 12:34.")
        );
    }

    #[test]
    fn reused_code_keeps_server_cooldown_and_resends_remaining() {
        let mut s = challenged();
        s.activate(Part::OtherEmail);
        assert!(matches!(s.activate(Part::Primary), Some(Request::Code(_))));
        s.code_requested(Ok(CodeChallenge {
            challenge_id: "challenge".into(),
            resend_after_seconds: Some(42),
            resends_remaining: Some(0),
            reused: true,
        }));
        assert_eq!(s.challenge.as_deref(), Some("challenge"));
        assert!(!s.resends_left());
        assert_eq!(
            s.status,
            Some("We already sent a code to this email. Enter it below.")
        );
    }

    #[test]
    fn exhausted_code_offers_a_new_code_and_blocks_verify() {
        let mut s = challenged();
        s.code.text = wide("ABC234");
        assert!(matches!(s.submit(), Some(Request::Verify { code, .. }) if code == "ABC234"));
        s.verify_failed("Wrong code".into(), Some(0));
        assert!(!s.editable());
        assert!(
            s.submit().is_none(),
            "Enter cannot verify an exhausted code"
        );
        assert_eq!(s.primary_label(), "Email me a new code");
        assert!(matches!(s.activate(Part::Primary), Some(Request::Code(_))));
        assert!(s.code.text.is_empty());
    }

    #[test]
    fn edits_clean_the_code_and_dim_the_error() {
        let mut s = challenged();
        s.error = Some("Wrong code".into());
        s.code.text = wide(" abc-23i4o5");
        s.edited();
        assert_eq!(s.code_text(), "ABC234");
        assert_eq!(s.error.as_deref(), Some("Wrong code"));
        assert!(s.error_stale);
    }

    #[test]
    fn requests_keep_the_error_until_the_result_replaces_it() {
        let mut s = challenged();
        s.verify_failed("Wrong code".into(), Some(3));
        s.code.text = wide("ABC235");
        s.edited();
        assert!(matches!(s.submit(), Some(Request::Verify { .. })));
        assert_eq!(s.error.as_deref(), Some("Wrong code"));
        s.verify_failed("Wrong code".into(), Some(2));
        assert!(!s.error_stale, "a new result shows at full strength");
        s.sent_at = Some(Instant::now() - RESEND_COOLDOWN);
        assert!(matches!(s.activate(Part::Resend), Some(Request::Code(_))));
        assert_eq!(s.error.as_deref(), Some("Wrong code"));
        s.code_requested(Ok(CodeChallenge {
            challenge_id: "challenge".into(),
            resend_after_seconds: None,
            resends_remaining: None,
            reused: false,
        }));
        assert!(s.error.is_none());
    }
}
