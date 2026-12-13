//! Inline dictation and iMessage-style voice notes in the composer.
//!
//! The microphone (`Dictate`) records inline inside the existing composer shell
//! with zero layout shift: no timer, no live italic transcription stack, and no
//! "Voice note" toggle. A 60 fps Multi-strata Signal Drift waveform with a
//! per-session randomized prismatic palette spans the open input area (or sits
//! beside existing draft text), with Stop (`■`, insert into draft) and Send
//! (`↑`, transcribe and send immediately) anchored right where the microphone
//! sits.
//!
//! Voice notes live under `+` → `Voice note`: a botanical-tinted inline pill
//! records with a live timer and Multi-strata waveform, then stops into an
//! inline playable preview with `+ Resume` (appending another take), Discard,
//! and `↑ Send`.
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::icons::{self, Icon};
use crate::overlay::Rect;
use crate::{App, EV_SCREEN};
use caper_client::uploads::{Body, Prepared};
use caper_client::voice_note::{
    self, LiveDictation, Recorder, RecorderEvent, StrataMeter, StrataSeed, StrataTheme,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::Result;
use windows_numerics::Vector2;

/// Reads the recorder and steps the Multi-strata waveform at 60 fps.
pub const TIMER_RECORDING: usize = 15;
/// Composer shell height (matches a single-line composer to prevent layout shift).
pub const BAR_H: f32 = 44.0;
const BTN: f32 = 30.0;
const BUTTON_H: f32 = 28.0;
/// Delay before showing "Starting microphone…" so fast mic startups never flash.
const STARTING_HINT_DELAY: Duration = Duration::from_millis(350);
/// Delay before showing "Transcribing…" so fast live dictation finishes cleanly.
const FINISHING_HINT_DELAY: Duration = Duration::from_millis(250);

/// Recording mode inside the composer shell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Mic button: inline prismatic dictation (`■` insert / `↑` send).
    Dictate,
    /// `+` → Voice note: botanical recording → inline playable preview pill.
    VoiceNote,
}

/// Interactive controls (and status text for UI Automation).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RPart {
    Discard,
    Status,
    Play,
    Resume,
    Stop,
    Send,
    Retry,
    Keep,
}

impl RPart {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn button(self) -> bool {
        self != Self::Status
    }
}

pub struct Recording {
    channel: String,
    mode: Mode,
    recorder: Recorder,
    /// Duration already recorded from earlier voice-note takes (for `+ Resume`).
    prefix_duration: Duration,
    /// When the microphone opened; elapsed counts from here.
    started: Option<Instant>,
    /// When Stop / Send was pressed (or 10:00 hit).
    stopping_at: Option<Instant>,
    /// Dictation only: after transcription finishes, send immediately (`↑`).
    send_after: bool,
    meter: StrataMeter,
    /// Live dictation stream (silent in UI, kept warm for fast finish).
    live: Option<LiveDictation>,
    /// When the session opened (used for anti-flash delay).
    opened: Instant,
}

impl Recording {
    fn elapsed(&self) -> Duration {
        let current = self
            .started
            .map(|started| started.elapsed())
            .unwrap_or_default();
        (self.prefix_duration + current).min(voice_note::MAX_DURATION)
    }

    fn sending(&self) -> bool {
        self.stopping_at.is_some()
    }
}

/// A finished dictation: transcribing (`error` None), or failed with its
/// audio kept.
pub struct Dictation {
    key: u64,
    channel: String,
    prepared: Arc<Prepared>,
    error: Option<String>,
    /// Whether the user clicked `↑` (finish & send immediately).
    send_after: bool,
    /// When transcription began (for the 250 ms anti-flash delay).
    started_at: Instant,
    /// Live dictation's final words, for the first attempt only.
    live: Option<LiveDictation>,
}

/// A stopped voice note ready for inline playback, `+ Resume`, Discard, or `↑ Send`.
pub struct VoicePreview {
    channel: String,
    pub(crate) prepared: Arc<Prepared>,
    samples: Vec<i16>,
    seed: StrataSeed,
}

// A window holds at most one, so the recording's inline waveform meter can stay unboxed.
#[allow(clippy::large_enum_variant)]
pub enum Rec {
    Recording(Recording),
    Dictation(Dictation),
    VoicePreview(VoicePreview),
}

impl Rec {
    fn channel(&self) -> &str {
        match self {
            Rec::Recording(r) => &r.channel,
            Rec::Dictation(d) => &d.channel,
            Rec::VoicePreview(v) => &v.channel,
        }
    }
}

/// The meter's bars: the forming one at the right edge, finished ones
/// scrolling left, pinching and fading over the left 40 px; quiet bars are
/// small dots in the theme's muted text and loud ones brighten toward its
/// text, so they read on light and dark themes (egui's `paint_live_levels`).
pub(crate) fn live_levels(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    levels: &[f32],
    pending: f32,
    scroll: f32,
) -> Result<()> {
    const BAR: f32 = 3.0;
    const STEP: f32 = 6.0;
    const MIN: f32 = 3.0;
    let (quiet, loud) = (
        gfx::color(crate::theme::text_muted(), 1.0),
        gfx::color(crate::theme::text(), 1.0),
    );
    let quiet = [quiet.r, quiet.g, quiet.b];
    let loud = [loud.r, loud.g, loud.b];
    let width = r.right - r.left;
    let height = r.bottom - r.top;
    if width <= 0.0 {
        return Ok(());
    }
    let smooth = |e0: f32, e1: f32, v: f32| {
        let t = ((v - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let brush =
        unsafe { dc.CreateSolidColorBrush(&gfx::color(crate::theme::text_muted(), 1.0), None)? };
    unsafe { dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED) };
    let mid = r.top + height / 2.0;
    for (age, level) in std::iter::once(&pending)
        .chain(levels.iter().rev())
        .enumerate()
    {
        let x = width - BAR - scroll * STEP - age as f32 * STEP;
        if x < -STEP {
            break;
        }
        let center = x + BAR / 2.0;
        let scale = 1.0 - 0.70 * (1.0 - smooth(0.0, 40.0_f32.min(0.8 * width), center));
        let alpha = smooth(0.0, 0.10 * width, center);
        if alpha < 0.02 {
            continue;
        }
        let level = voice_note::live_shape(*level);
        let h = (MIN * scale.max(0.6)).max(level * scale * height * 0.94);
        let w = BAR * (scale + 0.4).clamp(0.6, 1.0);
        let tint = (0.25 + 0.9 * level).min(1.0);
        let mix = |k: usize| quiet[k] + (loud[k] - quiet[k]) * tint;
        unsafe {
            brush.SetColor(&D2D1_COLOR_F {
                r: mix(0),
                g: mix(1),
                b: mix(2),
                a: alpha,
            });
        }
        let cx = r.left + x + BAR / 2.0;
        fill_round(
            dc,
            rect(cx - w / 2.0, mid - h / 2.0, cx + w / 2.0, mid + h / 2.0),
            w.min(h) / 2.0,
            &brush,
        );
    }
    unsafe { dc.PopAxisAlignedClip() };
    Ok(())
}

/// Draws the 4-layer Multi-strata Signal Drift waveform with a horizontal
/// gradient across the session's randomized palette (`PRISMATIC_PALETTE` for
/// inline dictation, `BOTANICAL_PALETTE` for voice notes).
pub(crate) fn draw_strata_wave(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    meter: &StrataMeter,
    frac: f32,
    t: f32,
) -> Result<()> {
    let width = r.right - r.left;
    let height = r.bottom - r.top;
    if width <= 4.0 || height <= 4.0 {
        return Ok(());
    }
    let factory = unsafe { g.d2d.GetFactory()? };
    let mid_y = r.top + height / 2.0;
    let pts = ((width / 4.5).round() as usize).clamp(32, 96);
    let dx = width / (pts - 1) as f32;

    // 5-stop horizontal gradient across the session's randomized palette,
    // fading smoothly from 0 alpha on the left edge.
    let colors = meter.seed.colors;
    let make_grad = |opacity: f32, fade_left: bool| -> Result<ID2D1LinearGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: gfx::color(colors[0], if fade_left { 0.0 } else { opacity * 0.25 }),
            },
            D2D1_GRADIENT_STOP {
                position: 0.24,
                color: gfx::color(colors[0], opacity * 0.55),
            },
            D2D1_GRADIENT_STOP {
                position: 0.48,
                color: gfx::color(colors[1], opacity),
            },
            D2D1_GRADIENT_STOP {
                position: 0.72,
                color: gfx::color(colors[2], opacity),
            },
            D2D1_GRADIENT_STOP {
                position: 0.88,
                color: gfx::color(colors[3], opacity),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: gfx::color(colors[4], opacity * 0.92),
            },
        ];
        unsafe {
            let collection = ID2D1RenderTarget::CreateGradientStopCollection(
                dc,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 {
                        X: r.left,
                        Y: mid_y,
                    },
                    endPoint: Vector2 {
                        X: r.right,
                        Y: mid_y,
                    },
                },
                None,
                &collection,
            )
        }
    };

    unsafe { dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };

    // Faint horizon line
    let horizon = make_grad(0.18, true)?;
    unsafe {
        dc.DrawLine(
            Vector2 {
                X: r.left,
                Y: mid_y,
            },
            Vector2 {
                X: r.right,
                Y: mid_y,
            },
            &horizon,
            1.0,
            None,
        );
    }

    // 4 nested strata from outermost (3) to innermost (0)
    let fill_alphas = [0.68_f32, 0.42, 0.24, 0.13];
    let edge_alphas = [0.78_f32, 0.50, 0.30, 0.16];
    for k in (0..4).rev() {
        let profile = meter.profile(k, pts, height, frac, t);
        let fill_brush = make_grad(fill_alphas[k], true)?;
        let edge_brush = make_grad(edge_alphas[k], true)?;

        let path = unsafe { factory.CreatePathGeometry()? };
        let sink = unsafe { path.Open()? };
        unsafe {
            sink.BeginFigure(
                Vector2 {
                    X: r.left,
                    Y: mid_y - profile[0],
                },
                D2D1_FIGURE_BEGIN_FILLED,
            );
            for (i, amp) in profile.iter().enumerate().skip(1) {
                sink.AddLine(Vector2 {
                    X: r.left + i as f32 * dx,
                    Y: mid_y - amp,
                });
            }
            for (i, amp) in profile.iter().enumerate().rev() {
                sink.AddLine(Vector2 {
                    X: r.left + i as f32 * dx,
                    Y: mid_y + amp,
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            dc.FillGeometry(&path, &fill_brush, None);
        }

        // Crisp upper & lower contour edges
        for sign in [-1.0_f32, 1.0_f32] {
            let line = unsafe { factory.CreatePathGeometry()? };
            let ls = unsafe { line.Open()? };
            unsafe {
                ls.BeginFigure(
                    Vector2 {
                        X: r.left,
                        Y: mid_y + sign * profile[0],
                    },
                    D2D1_FIGURE_BEGIN_HOLLOW,
                );
                for (i, amp) in profile.iter().enumerate().skip(1) {
                    ls.AddLine(Vector2 {
                        X: r.left + i as f32 * dx,
                        Y: mid_y + sign * amp,
                    });
                }
                ls.EndFigure(D2D1_FIGURE_END_OPEN);
                ls.Close()?;
                dc.DrawGeometry(&line, &edge_brush, if k == 0 { 1.35 } else { 0.9 }, None);
            }
        }
    }

    unsafe { dc.PopAxisAlignedClip() };
    Ok(())
}

/// Draws a static scrubbable Multi-strata prismatic waveform for a voice note.
pub(crate) fn draw_preview_strata(
    g: &Gfx,
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    peaks: &[u8],
    progress: f32,
    seed: &StrataSeed,
) -> Result<()> {
    let width = r.right - r.left;
    let height = r.bottom - r.top;
    if width <= 4.0 || height <= 4.0 {
        return Ok(());
    }
    let factory = unsafe { g.d2d.GetFactory()? };
    let mid_y = r.top + height / 2.0;
    let pts = ((width / 4.5).round() as usize).clamp(32, 96);
    let dx = width / (pts - 1) as f32;
    let colors = seed.colors;
    let clamped = progress.clamp(0.0, 1.0);

    let make_grad = |opacity: f32| -> Result<ID2D1LinearGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: gfx::color(colors[0], opacity * 0.72),
            },
            D2D1_GRADIENT_STOP {
                position: 0.25,
                color: gfx::color(colors[1], opacity),
            },
            D2D1_GRADIENT_STOP {
                position: 0.55,
                color: gfx::color(colors[2], opacity),
            },
            D2D1_GRADIENT_STOP {
                position: 0.82,
                color: gfx::color(colors[3], opacity),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: gfx::color(colors[4], opacity * 0.8),
            },
        ];
        let collection = unsafe {
            ID2D1RenderTarget::CreateGradientStopCollection(
                dc,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?
        };
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 {
                X: r.left,
                Y: mid_y,
            },
            endPoint: Vector2 {
                X: r.right,
                Y: mid_y,
            },
        };
        unsafe { dc.CreateLinearGradientBrush(&props, None, &collection) }
    };

    let profiles: [Vec<f32>; 4] = [
        StrataMeter::preview_profile(seed, peaks, 3, pts, height),
        StrataMeter::preview_profile(seed, peaks, 2, pts, height),
        StrataMeter::preview_profile(seed, peaks, 1, pts, height),
        StrataMeter::preview_profile(seed, peaks, 0, pts, height),
    ];

    let paint_strata = |intensity: f32| -> Result<()> {
        for (idx, alpha) in [(0usize, 0.17 * intensity), (1usize, 0.22 * intensity)] {
            let prof = &profiles[idx];
            let geo = unsafe { factory.CreatePathGeometry()? };
            let sink = unsafe { geo.Open()? };
            unsafe {
                sink.BeginFigure(
                    Vector2 {
                        X: r.left,
                        Y: mid_y - prof[0],
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                for (i, amp) in prof.iter().enumerate().skip(1) {
                    sink.AddLine(Vector2 {
                        X: r.left + i as f32 * dx,
                        Y: mid_y - amp,
                    });
                }
                for (i, amp) in prof.iter().enumerate().rev() {
                    sink.AddLine(Vector2 {
                        X: r.left + i as f32 * dx,
                        Y: mid_y + amp,
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                let brush = make_grad(alpha)?;
                dc.FillGeometry(&geo, &brush, None);
            }
        }

        let specs = [
            (0usize, 1.0_f32, 0.50_f32),
            (1, 1.55, 0.94),
            (2, 1.15, 0.72),
            (3, 1.0, 0.66),
        ];
        for (idx, stroke_w, alpha) in specs {
            let prof = &profiles[idx];
            let brush = make_grad(alpha * intensity)?;
            let bot_brush = make_grad(alpha * intensity * 0.58)?;
            for (sign, b, w) in [
                (-1.0_f32, &brush, stroke_w),
                (1.0, &bot_brush, stroke_w * 0.82),
            ] {
                let geo = unsafe { factory.CreatePathGeometry()? };
                let sink = unsafe { geo.Open()? };
                unsafe {
                    sink.BeginFigure(
                        Vector2 {
                            X: r.left,
                            Y: mid_y + sign * prof[0],
                        },
                        D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    for (i, amp) in prof.iter().enumerate().skip(1) {
                        sink.AddLine(Vector2 {
                            X: r.left + i as f32 * dx,
                            Y: mid_y + sign * amp,
                        });
                    }
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    dc.DrawGeometry(&geo, b, w, None);
                }
            }
        }
        Ok(())
    };

    if clamped <= 0.002 {
        unsafe { dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        let res = paint_strata(0.92);
        unsafe { dc.PopAxisAlignedClip() };
        return res;
    }

    let split_x = r.left + clamped * width;
    let right_clip = rect(split_x, r.top, r.right, r.bottom);
    unsafe { dc.PushAxisAlignedClip(&right_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    paint_strata(0.42)?;
    unsafe { dc.PopAxisAlignedClip() };

    let left_clip = rect(r.left, r.top, split_x, r.bottom);
    unsafe { dc.PushAxisAlignedClip(&left_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    paint_strata(1.0)?;
    unsafe { dc.PopAxisAlignedClip() };

    if clamped < 0.998 {
        let head = unsafe { dc.CreateSolidColorBrush(&gfx::color(0xF4F4F6, 0.88), None)? };
        unsafe {
            dc.DrawLine(
                Vector2 {
                    X: split_x,
                    Y: r.top + 3.0,
                },
                Vector2 {
                    X: split_x,
                    Y: r.bottom - 3.0,
                },
                &head,
                1.5,
                None,
            );
        }
    }
    Ok(())
}

impl App {
    /// The inline recording/preview state for the open conversation.
    pub fn rec(&self) -> Option<&Rec> {
        self.rec
            .as_ref()
            .filter(|r| self.ids.open.as_deref() == Some(r.channel()))
    }

    /// Why the microphone can't record here, or None when it can.
    pub fn mic_blocked(&self) -> Option<&'static str> {
        let live = self.live.as_ref()?;
        if !live.can_attach() {
            Some(live.attach_unavailable())
        } else if self.profile_recording_active()
            || matches!(self.rec, Some(Rec::Recording(_) | Rec::VoicePreview(_)))
        {
            Some("Finish the current recording first")
        } else if matches!(self.rec, Some(Rec::Dictation(_))) {
            Some("Finish the current dictation first")
        } else if self.gifs.is_some() {
            Some("Close the GIF picker first")
        } else {
            None
        }
    }

    /// Starts inline dictation from the composer's microphone button.
    pub fn start_recording(&mut self) {
        if self.mic_blocked().is_some() {
            return;
        }
        self.begin_recording(Mode::Dictate, Vec::new(), Duration::ZERO);
    }

    /// Starts an iMessage-style voice note from the `+` attach menu.
    pub fn start_voice_note(&mut self) {
        if self.mic_blocked().is_some() || !self.voice_note_allowed() {
            return;
        }
        self.begin_recording(Mode::VoiceNote, Vec::new(), Duration::ZERO);
    }

    /// Resumes recording onto an existing stopped voice-note preview (`+ Resume`).
    pub fn resume_voice_note(&mut self) {
        let Some(Rec::VoicePreview(prev)) = self.rec.take() else {
            return;
        };
        self.playback.stop();
        let prefix_dur = Duration::from_millis(prev.prepared.duration_ms.unwrap_or(0));
        self.begin_recording(Mode::VoiceNote, prev.samples, prefix_dur);
    }

    fn begin_recording(&mut self, mode: Mode, prefix: Vec<i16>, prefix_duration: Duration) {
        let (Some(channel), Some(live)) = (self.ids.open.clone(), &self.live) else {
            return;
        };
        self.status = None;
        self.playback.stop();
        let dictation = if mode == Mode::Dictate {
            live.profile_session()
                .map(|(_, api, token)| LiveDictation::start(api.base(), token, || {}))
        } else {
            None
        };
        let p = &live.voice.preferences;
        let recorder = Recorder::start_with_prefix(
            prefix,
            p.input.clone(),
            p.input_percent,
            p.processing_strength,
            dictation.as_ref(),
            || {},
        );
        let theme = StrataTheme::Prismatic;
        self.rec = Some(Rec::Recording(Recording {
            channel,
            mode,
            recorder,
            prefix_duration,
            started: None,
            stopping_at: None,
            send_after: false,
            meter: StrataMeter::new(theme),
            live: dictation,
            opened: Instant::now(),
        }));
        self.rec_changed();
    }

    /// Updates composer layout and arms the 60 fps waveform timer while recording.
    fn rec_changed(&mut self) {
        let needs_timer = matches!(self.rec, Some(Rec::Recording(_) | Rec::Dictation(_)));
        unsafe {
            if needs_timer {
                SetTimer(Some(self.hwnd), TIMER_RECORDING, 16, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_RECORDING);
            }
        }
        if self.rec().is_some() {
            self.set_composer_focus(false);
        }
        self.rec_hover = None;
        self.dirty.layout = true;
        self.dirty.composer = true;
        self.events |= EV_SCREEN;
        self.need = true;
    }

    /// Discards any active dictation, voice-note recording, or voice-note preview.
    pub fn discard_recording(&mut self) {
        if matches!(self.rec, Some(Rec::VoicePreview(_))) {
            self.playback.stop();
        }
        if self.rec.take().is_some() {
            self.rec_changed();
            self.set_composer_focus(true);
        }
    }

    /// Stops recording.
    /// - For dictation: `send_after = false` (`■`) inserts into the draft;
    ///   `send_after = true` (`↑`) inserts and sends immediately.
    /// - For voice notes: stops into the inline playable preview pill.
    pub fn finish_recording(&mut self, send_after: bool) {
        if let Some(Rec::Recording(r)) = &mut self.rec
            && r.started.is_some()
            && !r.sending()
        {
            r.stopping_at = Some(Instant::now());
            r.send_after = r.mode == Mode::Dictate && send_after;
            r.recorder.finish();
            if let Some(live) = &r.live {
                live.finish();
            }
        }
        self.dirty.composer = true;
        self.need = true;
    }

    /// 60 fps tick: polls recorder events and advances the Multi-strata waveform.
    pub fn recording_tick(&mut self) {
        loop {
            let event = match &self.rec {
                Some(Rec::Recording(r)) => r.recorder.poll(),
                _ => None,
            };
            let Some(event) = event else { break };
            self.recorder_event(event);
        }
        let now = Instant::now();
        if let Some(Rec::Recording(r)) = &mut self.rec
            && r.started.is_some()
            && !r.sending()
        {
            let level = voice_note::perceptual(r.recorder.level());
            r.meter.sample(level);
            let reduced = !crate::files::motion();
            r.meter.step(now, reduced);
            if r.elapsed() >= voice_note::MAX_DURATION {
                r.stopping_at = Some(now);
            }
        }
        if self.rec().is_some() {
            self.dirty.composer = true;
            self.need = true;
        }
    }

    fn recorder_event(&mut self, event: RecorderEvent) {
        match event {
            RecorderEvent::Started => {
                if let Some(Rec::Recording(r)) = &mut self.rec {
                    r.started = Some(Instant::now());
                }
                self.dirty.composer = true;
                self.need = true;
                return;
            }
            RecorderEvent::TooShort => {
                self.rec = None;
                self.set_composer_focus(true);
            }
            RecorderEvent::Failed(error) => {
                self.rec = None;
                self.status = Some((error, true));
                self.dirty.header = true;
                self.set_composer_focus(true);
            }
            RecorderEvent::Ready(prepared) => {
                let Some(Rec::Recording(r)) = self.rec.take() else {
                    return;
                };
                let lost = r.recorder.input_lost();
                let samples = r.recorder.take_samples();
                let prepared = Arc::new(*prepared);
                match r.mode {
                    Mode::VoiceNote => {
                        self.rec = Some(Rec::VoicePreview(VoicePreview {
                            channel: r.channel,
                            prepared,
                            samples,
                            seed: r.meter.seed,
                        }));
                    }
                    Mode::Dictate => {
                        self.rec = Some(Rec::Dictation(Dictation {
                            key: 0,
                            channel: r.channel,
                            prepared,
                            error: None,
                            send_after: r.send_after,
                            started_at: Instant::now(),
                            live: r.live,
                        }));
                        self.send_dictation();
                    }
                }
                if lost {
                    self.status = Some((voice_note::INPUT_LOST.into(), true));
                    self.dirty.header = true;
                }
            }
        }
        self.rec_changed();
    }

    /// Uploads and immediately sends the stopped voice-note preview (`↑ Send`).
    fn send_voice_preview(&mut self) {
        let Some(Rec::VoicePreview(prev)) = self.rec.take() else {
            return;
        };
        self.playback.stop();
        let reply = self.reply.as_ref().map(|r| r.target.id.clone());
        if let Some(live) = &mut self.live {
            match live.send_voice_now(prev.prepared, reply) {
                Ok(true) => self.cancel_reply(),
                Ok(false) => {}
                Err(e) => self.attach_error = Some(e),
            }
        }
        self.drafts_changed();
        self.rec_changed();
        self.set_composer_focus(true);
    }

    /// Stage by default; auto-send consumes only this recording and its reply.
    fn keep_voice(&mut self, prepared: Arc<Prepared>) {
        let reply = self.reply.as_ref().map(|r| r.target.id.clone());
        if let Some(live) = &mut self.live {
            match live.stage_voice(prepared, reply) {
                Ok(true) => self.cancel_reply(),
                Ok(false) => {}
                Err(e) => self.attach_error = Some(e),
            }
        }
        self.drafts_changed();
    }

    /// Transcribes the dictation (again, for Retry).
    fn send_dictation(&mut self) {
        let Some(Rec::Dictation(d)) = &mut self.rec else {
            return;
        };
        let Body::Memory(audio) = &d.prepared.body else {
            d.error = Some(voice_note::dictation_error(Some(400)).into());
            return;
        };
        let live = d.live.take();
        match self
            .live
            .as_mut()
            .and_then(|l| l.dictate(audio.clone(), d.prepared.content_type.clone(), live))
        {
            Some(key) => {
                d.key = key;
                d.error = None;
                d.started_at = Instant::now();
            }
            None => d.error = Some(voice_note::dictation_error(Some(401)).into()),
        }
    }

    /// The server's answer: inserts words into the composer (and sends immediately
    /// if the user clicked `↑`).
    pub fn dictated(&mut self, key: u64, result: std::result::Result<String, Option<u16>>) {
        let Some(Rec::Dictation(d)) = &self.rec else {
            return;
        };
        if d.key != key {
            return;
        }
        let send_after = d.send_after;
        let here = self.ids.open.as_deref() == Some(d.channel.as_str());
        let failure = match result {
            Err(status) => Some(voice_note::dictation_error(status).to_owned()),
            Ok(words) if words.trim().is_empty() => {
                self.rec = None;
                crate::icon_motion::shake(
                    crate::icon_motion::Surface::Composer,
                    crate::icon_motion::Kind::Mic,
                );
                self.rec_changed();
                self.set_composer_focus(true);
                return;
            }
            Ok(_) if !here => Some("Open the conversation again to insert them.".to_owned()),
            Ok(words) => (!self.insert_dictation(&words))
                .then(|| "Messages can be at most 4,000 characters.".to_owned()),
        };
        match failure {
            Some(error) => {
                if let Some(Rec::Dictation(d)) = &mut self.rec {
                    d.error = Some(error);
                }
                self.rec_changed();
            }
            None => {
                self.rec = None;
                self.rec_changed();
                if send_after {
                    let _ = self.send();
                } else {
                    self.set_composer_focus(true);
                }
            }
        }
    }

    /// Inserts dictated words over the composer's selection, spaced from
    /// the words around them. False when the draft would be too long.
    fn insert_dictation(&mut self, words: &str) -> bool {
        let (start, end) = self.composer.selection();
        let text = &self.composer.text;
        let before = String::from_utf16_lossy(&text[..start]);
        let after = String::from_utf16_lossy(&text[end..]);
        let spaced = voice_note::dictation_text(&before, &after, words);
        let length = before.chars().count() + spaced.chars().count() + after.chars().count();
        if length > 4000 {
            return false;
        }
        let spaced: Vec<u16> = spaced.encode_utf16().collect();
        self.composer.commit(&spaced);
        self.composer_changed();
        true
    }

    /// Constant composer height (no layout shift when entering/leaving dictation).
    pub fn rec_height(&self, _bw: f32) -> f32 {
        BAR_H
    }

    /// Interactive parts inside the composer shell, composer-local.
    pub fn rec_layout(&self, bw: f32) -> Vec<(RPart, D2D_RECT_F)> {
        let Some(rec) = self.rec() else {
            return Vec::new();
        };
        let cy = BAR_H / 2.0;
        let mut out = Vec::new();
        let width = |text: &str| {
            self.g
                .layout(&gfx::wide(text), &self.g.formats.button, 1e6)
                .map_or(60.0, |l| gfx::metrics(&l).widthIncludingTrailingWhitespace)
                + 20.0
        };
        let mut right = bw - 7.0;
        let mut push_right = |out: &mut Vec<_>, part, text: &str| {
            let w = width(text);
            out.push((
                part,
                rect(right - w, cy - BUTTON_H / 2.0, right, cy + BUTTON_H / 2.0),
            ));
            right -= w + 6.0;
        };
        match rec {
            Rec::Recording(r) if r.mode == Mode::Dictate => {
                // Anchored right where the Mic button sits: [■ Stop] [↑ Send]
                let send = rect(bw - 7.0 - BTN, cy - BTN / 2.0, bw - 7.0, cy + BTN / 2.0);
                let stop = rect(
                    send.left - 6.0 - BTN,
                    cy - BTN / 2.0,
                    send.left - 6.0,
                    cy + BTN / 2.0,
                );
                out.push((
                    RPart::Status,
                    rect(14.0, 6.0, stop.left - 10.0, BAR_H - 6.0),
                ));
                out.push((RPart::Stop, stop));
                out.push((RPart::Send, send));
            }
            Rec::Recording(_) => {
                // Botanical voice-note recording pill: [0:14] [wave] [× Discard] [■ Stop]
                let stop = rect(bw - 7.0 - BTN, cy - BTN / 2.0, bw - 7.0, cy + BTN / 2.0);
                let discard = rect(
                    stop.left - 6.0 - BTN,
                    cy - BTN / 2.0,
                    stop.left - 6.0,
                    cy + BTN / 2.0,
                );
                out.push((
                    RPart::Status,
                    rect(14.0, 6.0, discard.left - 8.0, BAR_H - 6.0),
                ));
                out.push((RPart::Discard, discard));
                out.push((RPart::Stop, stop));
            }
            Rec::VoicePreview(_) => {
                // Inline playable preview: [▶/❚❚] [wave] [0:14] [+ Resume] [×] [↑ Send]
                let play = rect(8.0, cy - BTN / 2.0, 8.0 + BTN, cy + BTN / 2.0);
                let send = rect(bw - 7.0 - BTN, cy - BTN / 2.0, bw - 7.0, cy + BTN / 2.0);
                let discard = rect(
                    send.left - 6.0 - BTN,
                    cy - BTN / 2.0,
                    send.left - 6.0,
                    cy + BTN / 2.0,
                );
                let resume = rect(
                    discard.left - 6.0 - BTN,
                    cy - BTN / 2.0,
                    discard.left - 6.0,
                    cy + BTN / 2.0,
                );
                out.push((RPart::Play, play));
                out.push((
                    RPart::Status,
                    rect(play.right + 8.0, 6.0, resume.left - 8.0, BAR_H - 6.0),
                ));
                out.push((RPart::Resume, resume));
                out.push((RPart::Discard, discard));
                out.push((RPart::Send, send));
            }
            Rec::Dictation(d) => {
                if d.error.is_some() {
                    push_right(&mut out, RPart::Discard, "Discard");
                    if self.voice_note_allowed() {
                        push_right(&mut out, RPart::Keep, "Keep as voice note");
                    }
                    push_right(&mut out, RPart::Retry, "Retry");
                }
                out.push((RPart::Status, rect(14.0, 6.0, right, BAR_H - 6.0)));
            }
        }
        out
    }

    pub fn voice_note_allowed(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.voice_note_blocked().is_none())
    }

    /// Screen-reader labels and status copy.
    pub fn rec_label(&self, part: RPart) -> String {
        let Some(rec) = self.rec() else {
            return String::new();
        };
        match (rec, part) {
            (Rec::Recording(r), RPart::Discard) => match r.mode {
                Mode::Dictate => "Discard dictation".into(),
                Mode::VoiceNote => "Discard voice note".into(),
            },
            (Rec::Recording(r), RPart::Stop) => match r.mode {
                Mode::Dictate => "Stop and insert into draft".into(),
                Mode::VoiceNote => "Stop to preview voice note".into(),
            },
            (Rec::Recording(_), RPart::Send) => "Finish and send".into(),
            (Rec::Recording(r), RPart::Status) => {
                if r.started.is_none() {
                    if r.opened.elapsed() >= STARTING_HINT_DELAY {
                        "Starting microphone\u{2026}".into()
                    } else {
                        String::new()
                    }
                } else if let Some(at) = r.stopping_at {
                    if at.elapsed() >= FINISHING_HINT_DELAY {
                        if r.mode == Mode::Dictate {
                            "Transcribing\u{2026}".into()
                        } else {
                            "Preparing voice note\u{2026}".into()
                        }
                    } else {
                        String::new()
                    }
                } else if r.mode == Mode::VoiceNote {
                    let time = voice_note::duration_label(r.elapsed().as_millis() as u64);
                    format!("Recording voice note, {time}")
                } else {
                    "Dictating".into()
                }
            }
            (Rec::VoicePreview(v), RPart::Play) => {
                let playing = self.playback.view().is_some_and(|view| {
                    view.playing && view.id == crate::playback::staged_id(&v.prepared)
                });
                if playing {
                    "Pause voice note".into()
                } else {
                    "Play voice note".into()
                }
            }
            (Rec::VoicePreview(_), RPart::Resume) => "Resume recording".into(),
            (Rec::VoicePreview(_), RPart::Discard) => "Discard voice note".into(),
            (Rec::VoicePreview(_), RPart::Send) => "Send voice note".into(),
            (Rec::VoicePreview(v), RPart::Status) => {
                let dur = voice_note::duration_label(v.prepared.duration_ms.unwrap_or(0));
                format!("Voice note preview, {dur}")
            }
            (Rec::Dictation(d), RPart::Status) => match &d.error {
                Some(e) => format!("Couldn\u{2019}t insert your words. {e}"),
                None if d.started_at.elapsed() >= FINISHING_HINT_DELAY => {
                    "Transcribing\u{2026}".into()
                }
                None => String::new(),
            },
            (Rec::Dictation(_), RPart::Discard) => "Discard".into(),
            (_, RPart::Retry) => "Retry".into(),
            (_, RPart::Keep) => "Keep as voice note".into(),
            _ => String::new(),
        }
    }

    pub fn rec_enabled(&self, part: RPart) -> bool {
        match (self.rec(), part) {
            (Some(Rec::Recording(r)), RPart::Stop | RPart::Send) => {
                r.started.is_some() && !r.sending()
            }
            (Some(_), _) => true,
            (None, _) => false,
        }
    }

    /// Interactive parts in client DIPs.
    pub fn rec_parts(&self) -> Vec<(RPart, Rect)> {
        let (bx, by, bw, _) = self.box_rect();
        self.rec_layout(bw)
            .into_iter()
            .map(|(p, r)| {
                (
                    p,
                    (bx + r.left, by + r.top, r.right - r.left, r.bottom - r.top),
                )
            })
            .collect()
    }

    /// The enabled button under (x, y).
    pub fn rec_at(&self, x: f32, y: f32) -> Option<RPart> {
        self.rec_parts()
            .into_iter()
            .find(|(p, (l, t, w, h))| {
                p.button() && self.rec_enabled(*p) && x >= *l && x < l + w && y >= *t && y < t + h
            })
            .map(|(p, _)| p)
    }

    /// A click (or UIA Invoke) on an inline recording or preview control.
    pub fn rec_activate(&mut self, part: RPart) {
        if !self.rec_enabled(part) {
            return;
        }
        match part {
            RPart::Discard => self.discard_recording(),
            RPart::Stop => self.finish_recording(false),
            RPart::Send => match self.rec() {
                Some(Rec::Recording(_)) => self.finish_recording(true),
                Some(Rec::VoicePreview(_)) => self.send_voice_preview(),
                _ => {}
            },
            RPart::Play => {
                if let Some(Rec::VoicePreview(v)) = self.rec() {
                    let prepared = v.prepared.clone();
                    self.play_staged(&prepared);
                }
            }
            RPart::Resume => self.resume_voice_note(),
            RPart::Retry => {
                self.send_dictation();
                self.rec_changed();
            }
            RPart::Keep => {
                if let Some(Rec::Dictation(d)) = self.rec.take() {
                    self.keep_voice(d.prepared);
                }
                self.rec_changed();
            }
            RPart::Status => {}
        }
    }

    pub fn track_rec_hover(&mut self) {
        let hover = self.pointer.and_then(|(x, y)| self.rec_at(x, y));
        if hover != self.rec_hover {
            self.rec_hover = hover;
            self.dirty.composer = true;
            self.need = true;
        }
    }

    /// Escape discards silently; Enter stops dictation into the draft (or sends a voice preview).
    pub fn rec_key(&mut self, enter: bool) -> bool {
        match self.rec() {
            Some(Rec::Recording(_)) if enter => self.finish_recording(false),
            Some(Rec::VoicePreview(_)) if enter => self.send_voice_preview(),
            Some(_) if !enter => self.discard_recording(),
            _ => return false,
        }
        true
    }

    /// Conversation changed: active recordings and voice previews are discarded.
    pub fn rec_follow(&mut self) {
        if let Some(Rec::Recording(r)) = &self.rec
            && self.ids.open.as_deref() != Some(r.channel.as_str())
        {
            self.discard_recording();
        } else if let Some(Rec::VoicePreview(v)) = &self.rec
            && self.ids.open.as_deref() != Some(v.channel.as_str())
        {
            self.discard_recording();
        } else {
            self.rec_changed();
        }
    }

    /// Draws the inline dictation / voice-note pill directly inside the composer shell
    /// with zero layout shift and no jarring enter/exit slide animation.
    pub fn draw_rec(&self, g: &Gfx, dc: &ID2D1DeviceContext, bw: f32) -> Result<()> {
        let Some(rec) = self.rec() else {
            return Ok(());
        };
        unsafe { dc.Clear(Some(&D2D1_COLOR_F::default())) };
        let body = rect(0.5, 0.5, bw - 0.5, BAR_H - 0.5);
        let is_voice_note = matches!(
            rec,
            Rec::Recording(Recording {
                mode: Mode::VoiceNote,
                ..
            }) | Rec::VoicePreview(_)
        );
        if is_voice_note {
            fill_round(
                dc,
                body,
                crate::theme::RADIUS_COMPOSER,
                &g.solid(crate::theme::surface_composer())?,
            );
            let tint = unsafe { dc.CreateSolidColorBrush(&gfx::color(0x638E46, 0.14), None)? };
            fill_round(dc, body, crate::theme::RADIUS_COMPOSER, &tint);
            let border = unsafe { dc.CreateSolidColorBrush(&gfx::color(0x77A659, 0.42), None)? };
            stroke_round(dc, body, crate::theme::RADIUS_COMPOSER, &border);
        } else {
            fill_round(
                dc,
                body,
                crate::theme::RADIUS_COMPOSER,
                &g.solid(crate::theme::surface_composer())?,
            );
            stroke_round(dc, body, crate::theme::RADIUS_COMPOSER, &g.brushes.border);
        }

        let parts = self.rec_layout(bw);
        let at = |p: RPart| parts.iter().find(|(q, _)| *q == p).map(|(_, r)| *r);
        let cy = BAR_H / 2.0;
        let state = |p: RPart| {
            if !self.rec_enabled(p) {
                0
            } else if self.rec_hover == Some(p) {
                2
            } else {
                1
            }
        };

        let now = Instant::now();
        match rec {
            Rec::Recording(r) if r.mode == Mode::Dictate => {
                let status = at(RPart::Status).unwrap_or(rect(14.0, 6.0, bw - 80.0, BAR_H - 6.0));
                let mut wave_left = status.left;
                // Keep existing draft text visible on the left when non-empty.
                let draft = String::from_utf16_lossy(&self.composer.text);
                if !draft.trim().is_empty() {
                    let max_draft_w = ((status.right - status.left) * 0.48).max(60.0);
                    let dl = g.layout(
                        &gfx::wide(draft.trim()),
                        &self.g.formats.direct_note,
                        max_draft_w,
                    )?;
                    let dm = gfx::metrics(&dl);
                    let clip = rect(status.left, 4.0, status.left + max_draft_w, BAR_H - 4.0);
                    unsafe { dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED) };
                    crate::text::draw(dc, &dl, status.left, cy - dm.height / 2.0, &g.brushes.text);
                    unsafe { dc.PopAxisAlignedClip() };
                    wave_left =
                        (status.left + dm.widthIncludingTrailingWhitespace.min(max_draft_w) + 12.0)
                            .min(status.right - 64.0);
                }
                let wave_rect = rect(wave_left, 5.0, status.right, BAR_H - 5.0);
                let live = r.started.is_some() && !r.sending();
                let hint = self.rec_label(RPart::Status);
                if live || hint.is_empty() {
                    let reduced = !crate::files::motion();
                    let (frac, t) = r.meter.phase(now, reduced);
                    draw_strata_wave(g, dc, wave_rect, &r.meter, frac, t)?;
                } else {
                    let l = g.layout(&gfx::wide(&hint), &g.formats.direct_note, 1e6)?;
                    let m = gfx::metrics(&l);
                    crate::text::draw(dc, &l, wave_left, cy - m.height / 2.0, &g.brushes.muted);
                }

                // [■ Stop] (insert into draft)
                if let Some(s_rect) = at(RPart::Stop) {
                    let st = state(RPart::Stop);
                    if st == 2 {
                        fill_round(dc, s_rect, crate::theme::RADIUS_PILL, &g.brushes.hover);
                    } else {
                        fill_round(
                            dc,
                            s_rect,
                            crate::theme::RADIUS_PILL,
                            &g.solid(crate::theme::surface_raised())?,
                        );
                    }
                    stroke_round(dc, s_rect, crate::theme::RADIUS_PILL, &g.brushes.border);
                    let k = BTN * 0.28;
                    icons::draw(
                        dc,
                        Icon::Square,
                        rect(
                            s_rect.left + k,
                            s_rect.top + k,
                            s_rect.right - k,
                            s_rect.bottom - k,
                        ),
                        crate::theme::text(),
                        if st > 0 { 0.92 } else { 0.45 },
                    );
                }
                // [↑ Send] (finish and send immediately)
                if let Some(s_rect) = at(RPart::Send) {
                    let st = state(RPart::Send);
                    let fill = if st == 0 {
                        crate::theme::surface_raised()
                    } else if st == 2 {
                        crate::theme::action_hover()
                    } else {
                        crate::theme::action()
                    };
                    fill_round(dc, s_rect, crate::theme::RADIUS_PILL, &g.solid(fill)?);
                    let k = BTN * 0.24;
                    icons::draw(
                        dc,
                        Icon::ArrowUp,
                        rect(
                            s_rect.left + k,
                            s_rect.top + k,
                            s_rect.right - k,
                            s_rect.bottom - k,
                        ),
                        if st > 0 {
                            crate::theme::on_action()
                        } else {
                            crate::theme::text_muted()
                        },
                        if st > 0 { 1.0 } else { 0.45 },
                    );
                }
            }
            Rec::Recording(r) => {
                // Botanical Voice Note recording pill: [0:14] [Botanical strata] [×] [■]
                let status = at(RPart::Status).unwrap_or(rect(14.0, 6.0, bw - 80.0, BAR_H - 6.0));
                let timer = voice_note::duration_label(r.elapsed().as_millis() as u64);
                let tl = g.layout(&gfx::wide(&timer), &g.formats.menu_title, 1e6)?;
                let tm = gfx::metrics(&tl);
                let green_brush = g.solid(0x88BC6A)?;
                crate::text::draw(dc, &tl, status.left, cy - tm.height / 2.0, &green_brush);
                let wave_rect = rect(
                    status.left + tm.widthIncludingTrailingWhitespace.max(32.0) + 10.0,
                    5.0,
                    status.right,
                    BAR_H - 5.0,
                );
                let live = r.started.is_some() && !r.sending();
                let hint = self.rec_label(RPart::Status);
                if live || hint.is_empty() || r.started.is_none() {
                    let reduced = !crate::files::motion();
                    let (frac, t) = r.meter.phase(now, reduced);
                    draw_strata_wave(g, dc, wave_rect, &r.meter, frac, t)?;
                } else {
                    let l = g.layout(&gfx::wide(&hint), &g.formats.direct_note, 1e6)?;
                    let m = gfx::metrics(&l);
                    crate::text::draw(
                        dc,
                        &l,
                        wave_rect.left,
                        cy - m.height / 2.0,
                        &g.brushes.muted,
                    );
                }

                if let Some(d_rect) = at(RPart::Discard) {
                    if self.rec_hover == Some(RPart::Discard) {
                        fill_round(dc, d_rect, crate::theme::RADIUS_PILL, &g.brushes.hover);
                    }
                    let k = BTN * 0.25;
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(
                            d_rect.left + k,
                            d_rect.top + k,
                            d_rect.right - k,
                            d_rect.bottom - k,
                        ),
                        if self.rec_hover == Some(RPart::Discard) {
                            crate::theme::text()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                }
                if let Some(s_rect) = at(RPart::Stop) {
                    let st = state(RPart::Stop);
                    let fill = if st == 0 {
                        crate::theme::surface_raised()
                    } else if st == 2 {
                        0x4E7835
                    } else {
                        0x638E46
                    };
                    fill_round(dc, s_rect, crate::theme::RADIUS_PILL, &g.solid(fill)?);
                    let k = BTN * 0.28;
                    icons::draw(
                        dc,
                        Icon::Square,
                        rect(
                            s_rect.left + k,
                            s_rect.top + k,
                            s_rect.right - k,
                            s_rect.bottom - k,
                        ),
                        0xFFFFFF,
                        if st > 0 { 1.0 } else { 0.45 },
                    );
                }
            }
            Rec::VoicePreview(v) => {
                // Botanical Voice Note preview pill: [▶/❚❚] [bars] [0:14] [+ Resume] [×] [↑ Send]
                let view = self
                    .playback
                    .view()
                    .filter(|pv| pv.id == crate::playback::staged_id(&v.prepared));
                let playing = view.as_ref().is_some_and(|pv| pv.playing);
                let total_ms = v.prepared.duration_ms.unwrap_or(0);
                let pos_ms = view.as_ref().and_then(|pv| pv.position).unwrap_or(0);
                let progress = if total_ms > 0 {
                    (pos_ms as f32 / total_ms as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };

                if let Some(p_rect) = at(RPart::Play) {
                    let fill = if self.rec_hover == Some(RPart::Play) {
                        0x4E7835
                    } else {
                        0x638E46
                    };
                    fill_round(dc, p_rect, crate::theme::RADIUS_PILL, &g.solid(fill)?);
                    let k = BTN * 0.27;
                    icons::draw(
                        dc,
                        if playing { Icon::Pause } else { Icon::Play },
                        rect(
                            p_rect.left + k,
                            p_rect.top + k,
                            p_rect.right - k,
                            p_rect.bottom - k,
                        ),
                        0xFFFFFF,
                        1.0,
                    );
                }

                let status = at(RPart::Status).unwrap_or(rect(46.0, 6.0, bw - 120.0, BAR_H - 6.0));
                let shown_ms = if playing { pos_ms } else { total_ms };
                let dur = voice_note::duration_label(shown_ms);
                let dl = g.layout(&gfx::wide(&dur), &g.formats.menu_title, 1e6)?;
                let dm = gfx::metrics(&dl);
                let time_w = dm.widthIncludingTrailingWhitespace.max(30.0);
                let bars_rect = rect(
                    status.left,
                    6.0,
                    (status.right - time_w - 8.0).max(status.left + 20.0),
                    BAR_H - 6.0,
                );
                let peaks = v
                    .prepared
                    .voice
                    .as_ref()
                    .and_then(|v| v.waveform.as_deref())
                    .and_then(voice_note::decode_base64)
                    .unwrap_or_default();
                draw_preview_strata(g, dc, bars_rect, &peaks, progress, &v.seed)?;
                let green_brush = g.solid(0x88BC6A)?;
                crate::text::draw(
                    dc,
                    &dl,
                    status.right - time_w,
                    cy - dm.height / 2.0,
                    &green_brush,
                );

                // [+ Resume]
                if let Some(r_rect) = at(RPart::Resume) {
                    if self.rec_hover == Some(RPart::Resume) {
                        fill_round(dc, r_rect, crate::theme::RADIUS_PILL, &g.brushes.hover);
                    }
                    let k = BTN * 0.25;
                    icons::draw(
                        dc,
                        Icon::Plus,
                        rect(
                            r_rect.left + k,
                            r_rect.top + k,
                            r_rect.right - k,
                            r_rect.bottom - k,
                        ),
                        if self.rec_hover == Some(RPart::Resume) {
                            crate::theme::text()
                        } else {
                            0x88BC6A
                        },
                        1.0,
                    );
                }
                // [× Discard]
                if let Some(d_rect) = at(RPart::Discard) {
                    if self.rec_hover == Some(RPart::Discard) {
                        fill_round(dc, d_rect, crate::theme::RADIUS_PILL, &g.brushes.hover);
                    }
                    let k = BTN * 0.25;
                    icons::draw(
                        dc,
                        Icon::Close,
                        rect(
                            d_rect.left + k,
                            d_rect.top + k,
                            d_rect.right - k,
                            d_rect.bottom - k,
                        ),
                        if self.rec_hover == Some(RPart::Discard) {
                            crate::theme::text()
                        } else {
                            crate::theme::text_muted()
                        },
                        1.0,
                    );
                }
                // [↑ Send]
                if let Some(s_rect) = at(RPart::Send) {
                    let fill = if self.rec_hover == Some(RPart::Send) {
                        crate::theme::action_hover()
                    } else {
                        crate::theme::action()
                    };
                    fill_round(dc, s_rect, crate::theme::RADIUS_PILL, &g.solid(fill)?);
                    let k = BTN * 0.24;
                    icons::draw(
                        dc,
                        Icon::ArrowUp,
                        rect(
                            s_rect.left + k,
                            s_rect.top + k,
                            s_rect.right - k,
                            s_rect.bottom - k,
                        ),
                        crate::theme::on_action(),
                        1.0,
                    );
                }
            }
            Rec::Dictation(d) => {
                let status = at(RPart::Status).unwrap_or(rect(14.0, 6.0, bw - 14.0, BAR_H - 6.0));
                let text = self.rec_label(RPart::Status);
                if !text.is_empty() {
                    let l = g.layout(
                        &gfx::wide(&text),
                        &g.formats.direct_note,
                        (status.right - status.left).max(1.0),
                    )?;
                    let m = gfx::metrics(&l);
                    let brush = if d.error.is_some() {
                        &g.brushes.error
                    } else {
                        &g.brushes.muted
                    };
                    crate::text::draw(dc, &l, status.left, cy - m.height / 2.0, brush);
                }
                for part in [RPart::Retry, RPart::Keep, RPart::Discard] {
                    if let Some(r) = at(part) {
                        let label = self.rec_label(part);
                        crate::overlay::draw_button(
                            g,
                            dc,
                            &label,
                            (r.left, r.top, r.right - r.left, r.bottom - r.top),
                            crate::overlay::Tone::Secondary,
                            state(part),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}
