//! Voice & audio in Settings: Microphone and Speaker pickers with volumes and
//! inline speaker test, plus the unified Microphone check studio with one
//! Multi-strata Signal Drift waveform (shared with chat voice messages) and an
//! inline Natural / Enhanced A/B comparison toggle. The shared
//! `caper_client::voice::Voice` runs the devices and tests; closing Settings or
//! leaving the Voice & audio tab ends them cleanly. Choices persist as
//! `"audio-preferences-v1"`, and only against the production server, as Launch
//! at login.
use super::{Builder, Item, Page, SPart, Settings, Style, Tab, launch_allowed};
use crate::fill_bar::value;
use crate::gfx::{self, Gfx, fill_round, rect, stroke_round};
use crate::overlay::Rect;
use crate::{App, text};
use caper_client::voice::{MicrophoneState, Preferences, Voice, VoiceOperation};
use caper_client::voice_note::{self, StrataSeed};
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::Result;

/// Steps the recording waveform and playback playhead (~30 fps while active).
pub const TIMER_AUDIO: usize = 13;
const SLIDER_H: f32 = 50.0;
/// The track's centre below a slider's top, under its label and value.
const TRACK_Y: f32 = 34.0;
const CARD_PAD: f32 = 14.0;
const COL_GAP: f32 = 12.0;
const WAVE_H: f32 = 82.0;
pub(super) const WAVE_PAD_X: f32 = 12.0;
const CONTROLS_H: f32 = 34.0;
const CLOCK_W: f32 = 108.0;

/// The microphone test's step.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mic {
    #[default]
    Idle,
    Preparing,
    Recording,
    /// User pressed Stop recording; capture is closing and finalising.
    Finishing,
    /// A changed volume or enhancement prepares a new comparison.
    Processing,
    Ready,
    /// Playing the natural (false) or enhanced sample.
    Playing(bool),
}

/// What the Voice & audio view shows (`snapshot`).
#[derive(Clone, Default, PartialEq, Debug)]
pub struct AudioSnap {
    /// Each picker's choices, the system default first, and the chosen one
    /// (None: the saved device isn't connected).
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub has_inputs: bool,
    pub has_outputs: bool,
    pub input: Option<usize>,
    pub output: Option<usize>,
    pub refreshing: bool,
    pub device_error: Option<String>,
    pub input_percent: u16,
    pub master_percent: u16,
    pub strength: u8,
    pub speaker_testing: bool,
    pub speaker_failed: bool,
    pub mic: Mic,
    /// The recording's time so far, as "3.2s" (updated in-place without relayout).
    pub elapsed: Option<String>,
    /// The recorded sample's length (seconds) and whether nothing was heard.
    pub recorded: Option<(f32, bool)>,
    pub mic_error: Option<String>,
    /// Recorded Multi-strata waveform peaks (0–255) for Natural and Enhanced.
    pub natural_waveform: Vec<u8>,
    pub enhanced_waveform: Vec<u8>,
    /// Current playback progress (0.0–1.0) while playing a recorded sample.
    pub playback_progress: f32,
}

impl AudioSnap {
    /// True when two snapshots produce the exact same Settings layout geometry
    /// (ignoring volatile 30 fps clock text and playback progress).
    pub fn same_layout(&self, other: &Self) -> bool {
        self.inputs == other.inputs
            && self.outputs == other.outputs
            && self.has_inputs == other.has_inputs
            && self.has_outputs == other.has_outputs
            && self.input == other.input
            && self.output == other.output
            && self.refreshing == other.refreshing
            && self.device_error == other.device_error
            && self.input_percent == other.input_percent
            && self.master_percent == other.master_percent
            && self.strength == other.strength
            && self.speaker_testing == other.speaker_testing
            && self.speaker_failed == other.speaker_failed
            && self.mic == other.mic
            && self.recorded == other.recorded
            && self.mic_error == other.mic_error
            && self.natural_waveform == other.natural_waveform
            && self.enhanced_waveform == other.enhanced_waveform
    }
}

fn format_clock(seconds: f32) -> String {
    let whole = seconds.max(0.0).round() as u32;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// A device row's label: the system default's row is named for its device,
/// with the Default tag.
fn row_label(id: &Option<String>, name: &Option<String>) -> String {
    match (id, name) {
        (None, Some(name)) => format!("{name} \u{b7} Default"),
        (None, None) => "System default".into(),
        (Some(_), name) => name.clone().unwrap_or_default(),
    }
}

pub fn snapshot(v: &Voice) -> AudioSnap {
    let choices = |input: bool| {
        v.device_rows(input)
            .iter()
            .map(|(id, name)| row_label(id, name))
            .collect()
    };
    let (mic, recorded, elapsed) = match &v.microphone {
        MicrophoneState::Idle => (Mic::Idle, None, None),
        MicrophoneState::Preparing => (Mic::Preparing, None, None),
        MicrophoneState::Recording(started) => (
            Mic::Recording,
            None,
            Some(format!("{:.1}s", started.elapsed().as_secs_f32().min(30.0))),
        ),
        MicrophoneState::Finishing => (Mic::Finishing, None, None),
        MicrophoneState::Processing(r) => (Mic::Processing, Some(*r), None),
        MicrophoneState::Ready(r) => (Mic::Ready, Some(*r), None),
        MicrophoneState::Playing { recorded, enhanced } => {
            (Mic::Playing(*enhanced), Some(*recorded), None)
        }
    };
    let p = &v.preferences;
    AudioSnap {
        inputs: choices(true),
        outputs: choices(false),
        has_inputs: !v.inputs.is_empty() || v.default_input.is_some(),
        has_outputs: !v.outputs.is_empty() || v.default_output.is_some(),
        input: v.chosen_device_row(true),
        output: v.chosen_device_row(false),
        refreshing: v.refreshing_devices,
        device_error: v.device_error.clone(),
        input_percent: p.input_percent,
        master_percent: p.master_percent,
        strength: p.processing_strength,
        speaker_testing: v.speaker_testing,
        speaker_failed: v.speaker_failed,
        mic,
        elapsed,
        recorded: recorded.map(|r| (r.seconds, r.silent)),
        mic_error: v.microphone_error.clone(),
        natural_waveform: v.natural_waveform.clone(),
        enhanced_waveform: v.enhanced_waveform.clone(),
        playback_progress: v.mic_playback_progress(),
    }
}

fn preferences_path() -> Option<std::path::PathBuf> {
    if !launch_allowed() {
        return None;
    }
    let base = std::path::PathBuf::from(std::env::var_os("APPDATA")?);
    Some(
        base.join("Caper")
            .join("windows")
            .join("audio-preferences-v1.json"),
    )
}

/// The saved devices and volumes, as egui restores them. Until this client
/// has saved its own, the egui client's (the Caper this one replaced) carry
/// over from its storage, `%APPDATA%\Caper\data\app.ron`.
pub fn restore_preferences() -> Option<Preferences> {
    let path = preferences_path()?;
    let json = match std::fs::read_to_string(&path) {
        Ok(json) => json,
        Err(_) => {
            let egui = path.parent()?.parent()?.join("data").join("app.ron");
            egui_preferences(&std::fs::read_to_string(egui).ok()?)?
        }
    };
    Some(Preferences::restore(&json))
}

/// "audio-preferences-v1" from eframe's storage file (a RON map of strings).
fn egui_preferences(ron: &str) -> Option<String> {
    let mut map: std::collections::HashMap<String, String> = ron::from_str(ron).ok()?;
    map.remove("audio-preferences-v1")
}

/// Your microphone's (`input`) or speakers' volume, 0–200%.
pub fn set_volume(v: &mut Voice, input: bool, percent: u16) {
    let percent = percent.min(200);
    let strength = v.preferences.processing_strength;
    if input && percent != v.preferences.input_percent {
        v.set_input_processing(percent, strength);
    } else if !input && percent != v.preferences.master_percent {
        v.set_master_gain(percent);
    }
}

pub fn save_preferences(preferences: &Preferences) {
    let Some(path) = preferences_path() else {
        return;
    };
    let saved = serde_json::to_string(preferences).map_err(std::io::Error::other);
    let result = saved.and_then(|json| {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, json)
    });
    if let Err(e) = result {
        eprintln!("saving audio preferences failed: {e}");
    }
}

/// A slider's track ends inside its rectangle, clear of the knob.
fn track(x: f32, w: f32) -> (f32, f32) {
    (x + 8.0, x + w - 8.0)
}

impl Builder<'_> {
    /// Unified Voice & audio pane: Devices (side-by-side Input/Microphone &
    /// Output/Speaker cards with volumes) + zero-shift Sound check studio with
    /// one Multi-strata waveform, paired Test microphone / Test speakers controls,
    /// and Natural / Enhanced toggle.
    pub(super) fn audio(&mut self, s: &AudioSnap, sample_mode: bool) -> Result<()> {
        const REFRESH_H: f32 = 26.0;
        let header_y = self.y;
        let refresh_label = if s.refreshing {
            "Refreshing\u{2026}"
        } else {
            "Refresh"
        };
        let refresh_w = self
            .width("Refresh", Style::Label)?
            .max(self.width("Refreshing\u{2026}", Style::Label)?)
            + 18.0;
        let heading_h = self.measure("Devices", Style::Section, self.inner - refresh_w - 8.0)?;
        self.place(
            "Devices",
            Style::Section,
            (
                0.0,
                header_y + (REFRESH_H - heading_h).max(0.0) / 2.0,
                self.inner - refresh_w - 8.0,
                heading_h,
            ),
        );
        self.push(
            SPart::RefreshDevices,
            (self.inner - refresh_w, header_y, refresh_w, REFRESH_H),
            refresh_label,
        );
        self.y = header_y + REFRESH_H.max(heading_h) + 12.0;

        if self.inner >= 440.0 {
            let row_top = self.y;
            let col_w = ((self.inner - COL_GAP) / 2.0).floor();
            let left_frame = self.frames.len();
            self.device_card_at(s, true, 0.0, col_w)?;
            let left_bottom = self.y;
            self.y = row_top;
            let right_frame = self.frames.len();
            self.device_card_at(s, false, col_w + COL_GAP, col_w)?;
            let right_bottom = self.y;
            let bottom = left_bottom.max(right_bottom);
            let h = bottom - row_top;
            self.frames[left_frame].0.3 = h;
            self.frames[right_frame].0.3 = h;
            self.y = bottom;
        } else {
            let w = self.inner;
            self.device_card_at(s, true, 0.0, w)?;
            self.y += 12.0;
            self.device_card_at(s, false, 0.0, w)?;
        }
        if let Some(e) = &s.device_error {
            self.y += 8.0;
            self.text(e, Style::Error)?;
        }
        self.y += 16.0;
        self.microphone_studio(s, sample_mode)
    }

    fn device_card_at(&mut self, s: &AudioSnap, input: bool, x: f32, w: f32) -> Result<()> {
        let top = self.y;
        let card_x = x + CARD_PAD;
        let card_w = (w - 2.0 * CARD_PAD).max(140.0);
        self.y += CARD_PAD;
        let (kind, choices, has_devices, chosen) = if input {
            ("Input \u{b7} Microphone", &s.inputs, s.has_inputs, s.input)
        } else {
            ("Output \u{b7} Speaker", &s.outputs, s.has_outputs, s.output)
        };
        let kh = self.measure(kind, Style::Title, card_w)?;
        self.place(kind, Style::Title, (card_x, self.y, card_w, kh));
        self.y += kh + 8.0;

        for (k, name) in choices.iter().enumerate() {
            let part = if input {
                SPart::Input(k)
            } else {
                SPart::Output(k)
            };
            let row_h = (self.measure(name, Style::Label, (card_w - 26.0).max(60.0))? + 8.0)
                .max(super::ROW_H);
            self.items.push(Item {
                part,
                rect: (card_x, self.y, card_w, row_h),
                text: name.into(),
                style: Style::Label,
                face: None,
            });
            self.y += row_h;
        }
        if chosen.is_none() {
            let msg = "Saved device (unavailable)";
            let h = self.measure(msg, Style::Detail, card_w)?;
            self.place(msg, Style::Detail, (card_x, self.y, card_w, h));
            self.y += h + 4.0;
        }
        if !has_devices && s.device_error.is_none() {
            let hint = if s.refreshing {
                "Finding devices\u{2026}"
            } else {
                "No devices found. Check system audio settings."
            };
            let h = self.measure(hint, Style::Detail, card_w)?;
            self.place(hint, Style::Detail, (card_x, self.y, card_w, h));
            self.y += h + 4.0;
        }
        self.y += 8.0;
        let (part, label) = if input {
            (SPart::MicVolume, "Input volume")
        } else {
            (SPart::SpeakerVolume, "Output volume")
        };
        self.slider_in(part, label, card_x, card_w);
        self.y += CARD_PAD;
        self.frames
            .push(((x, top, w, self.y - top), crate::theme::border()));
        Ok(())
    }

    /// A slider: a volume is a Fill bar carrying its own label and percent;
    /// Voice enhancement keeps its label row over a track.
    pub(super) fn slider_in(&mut self, part: SPart, label: &str, x: f32, w: f32) {
        let h = if part.is_volume() {
            crate::fill_bar::HEIGHT
        } else {
            SLIDER_H
        };
        self.items.push(Item {
            part,
            rect: (x, self.y, w, h),
            text: label.into(),
            style: Style::Label,
            face: None,
        });
        self.y += h;
    }

    /// A line of text at `rect` (body-local), outside the stack.
    fn place(&mut self, text: &str, style: Style, rect: Rect) {
        self.items.push(Item {
            part: SPart::Text(self.texts),
            rect,
            text: text.into(),
            style,
            face: None,
        });
        self.texts += 1;
    }

    fn microphone_studio(&mut self, s: &AudioSnap, _sample_mode: bool) -> Result<()> {
        let card_top = self.y;
        let cx = CARD_PAD;
        let cw = (self.inner - 2.0 * CARD_PAD).max(160.0);
        self.y += CARD_PAD;

        let recording = s.mic == Mic::Recording;
        let has_playable = s.recorded.is_some_and(|(_, silent)| !silent);
        let is_silent = s.recorded.is_some_and(|(_, silent)| silent);

        // Unified Sound check header: title with reserved clock slot on the right, subtitle below.
        self.audio_clock_y = self.y;
        let heading = "Sound check";
        let subtitle =
            "Only you can hear this. Test your speakers or compare Natural and Enhanced mic audio.";
        let title_w = (cw - CLOCK_W - 12.0).max(120.0);
        let hh = self.measure(heading, Style::Title, title_w)?;
        let sh = self.measure(subtitle, Style::Detail, cw)?;
        self.place(heading, Style::Title, (cx, self.y, title_w, hh));
        self.place(subtitle, Style::Detail, (cx, self.y + hh + 3.0, cw, sh));
        self.y += hh + 3.0 + sh + 10.0;

        // Unified Multi-strata waveform stage (live while recording, scrubbable once audible).
        let meter_label = if recording {
            "Live microphone waveform"
        } else if has_playable {
            "Recorded audio waveform"
        } else {
            "Microphone waveform idle"
        };
        self.items.push(Item {
            part: SPart::Meter,
            rect: (cx, self.y, cw, WAVE_H),
            text: meter_label.into(),
            style: Style::Label,
            face: None,
        });
        self.y += WAVE_H + 12.0;

        let speaker_label = if s.speaker_testing {
            "Stop test"
        } else {
            "Test speakers"
        };
        let speaker_w = (self
            .width("Test speakers", Style::Label)?
            .max(self.width("Stop test", Style::Label)?)
            + crate::overlay::BUTTON_ICON_W
            + 22.0)
            .min(cw);

        // Fixed-height controls bar: Test microphone and Test speakers sit side-by-side
        // so audio tests have matching wording and placement across states.
        if has_playable {
            let playing = matches!(s.mic, Mic::Playing(_));
            let play_label = if playing { "Stop" } else { "Play" };
            let play_w = (self
                .width("Play", Style::Label)?
                .max(self.width("Stop", Style::Label)?)
                + crate::overlay::BUTTON_ICON_W
                + 22.0)
                .max(76.0);
            self.items.push(Item {
                part: SPart::SamplePlay,
                rect: (cx, self.y, play_w, CONTROLS_H),
                text: play_label.into(),
                style: Style::Label,
                face: None,
            });
            let again_label = "Record again";
            let again_w =
                self.width(again_label, Style::Label)? + crate::overlay::BUTTON_ICON_W + 20.0;
            self.items.push(Item {
                part: SPart::MicTest,
                rect: (cx + play_w + 8.0, self.y, again_w, CONTROLS_H),
                text: again_label.into(),
                style: Style::Label,
                face: None,
            });
            let speaker_x = cx + play_w + 8.0 + again_w + 8.0;
            let left_end = speaker_x + speaker_w;
            self.items.push(Item {
                part: SPart::SpeakerTest,
                rect: (speaker_x, self.y, speaker_w, CONTROLS_H),
                text: speaker_label.into(),
                style: Style::Label,
                face: None,
            });

            // Segmented Natural | Enhanced toggle on the right (or cleanly below if tight).
            let nat_w = self.width("Natural", Style::Label)? + 20.0;
            let enh_w = self.width("Enhanced", Style::Label)? + 20.0;
            let seg_total = nat_w + 4.0 + enh_w;
            let seg_x = cx + cw - seg_total;
            let (seg_x, seg_y) = if seg_x >= left_end + 8.0 {
                (seg_x, self.y)
            } else {
                self.y += CONTROLS_H + 8.0;
                (cx, self.y)
            };
            self.items.push(Item {
                part: SPart::Sample(false),
                rect: (seg_x, seg_y, nat_w, CONTROLS_H),
                text: "Natural".into(),
                style: Style::Label,
                face: None,
            });
            self.items.push(Item {
                part: SPart::Sample(true),
                rect: (seg_x + nat_w + 4.0, seg_y, enh_w, CONTROLS_H),
                text: "Enhanced".into(),
                style: Style::Label,
                face: None,
            });
            self.y += CONTROLS_H + 10.0;
        } else {
            let action_label = match s.mic {
                Mic::Recording => "Stop recording",
                Mic::Preparing => "Connecting\u{2026}",
                Mic::Finishing => "Finishing\u{2026}",
                _ if is_silent => "Record again",
                _ => "Test microphone",
            };
            let mut action_w = 0.0_f32;
            for label in [
                "Test microphone",
                "Stop recording",
                "Record again",
                "Connecting\u{2026}",
                "Finishing\u{2026}",
            ] {
                action_w = action_w.max(self.width(label, Style::Label)?);
            }
            let action_w = (action_w + crate::overlay::BUTTON_ICON_W + 24.0).min(cw);
            self.items.push(Item {
                part: SPart::MicTest,
                rect: (cx, self.y, action_w, CONTROLS_H),
                text: action_label.into(),
                style: Style::Label,
                face: None,
            });
            let speaker_x = cx + action_w + 8.0;
            self.items.push(Item {
                part: SPart::SpeakerTest,
                rect: (speaker_x, self.y, speaker_w, CONTROLS_H),
                text: speaker_label.into(),
                style: Style::Label,
                face: None,
            });
            let hint = "Up to 30s";
            let hw = self.width(hint, Style::Detail)?;
            let hh_hint = self.measure(
                hint,
                Style::Detail,
                (cw - action_w - speaker_w - 20.0).max(60.0),
            )?;
            if speaker_x + speaker_w + 12.0 + hw <= cx + cw {
                self.place(
                    hint,
                    Style::Detail,
                    (
                        cx + cw - hw,
                        self.y + (CONTROLS_H - hh_hint) / 2.0,
                        hw,
                        hh_hint,
                    ),
                );
            }
            self.y += CONTROLS_H + 10.0;
        }

        if s.speaker_failed {
            let err = "Couldn\u{2019}t play test audio. Check your output device and try again.";
            let eh = self.measure(err, Style::Error, cw)?;
            self.place(err, Style::Error, (cx, self.y, cw, eh));
            self.y += eh + 8.0;
        }
        if let Some(e) = &s.mic_error {
            let eh = self.measure(e, Style::Error, cw)?;
            self.place(e, Style::Error, (cx, self.y, cw, eh));
            self.y += eh + 8.0;
        }

        // Integrated Voice enhancement slider inside the studio card.
        self.y += 4.0;
        self.slider_in(SPart::Enhancement, "Voice enhancement", cx, cw);
        let h = self.measure("Natural", Style::Detail, 1e6)?;
        let nat_w = self.width("Natural", Style::Detail)?;
        let enh_w = self.width("Enhanced", Style::Detail)?;
        self.place("Natural", Style::Detail, (cx, self.y, nat_w, h));
        self.place(
            "Enhanced",
            Style::Detail,
            (cx + cw - enh_w, self.y, enh_w, h),
        );
        self.y += h + 6.0;
        let desc = "Cuts low rumble, evens out volume, and boosts vocal clarity.";
        let dh = self.measure(desc, Style::Detail, cw)?;
        self.place(desc, Style::Detail, (cx, self.y, cw, dh));
        self.y += dh + CARD_PAD;

        self.frames.push((
            (0.0, card_top, self.inner, self.y - card_top),
            if recording {
                crate::theme::terracotta()
            } else {
                crate::theme::border()
            },
        ));
        Ok(())
    }
}

impl Settings {
    /// A slider's value, maximum and default.
    pub fn gauge(&self, part: SPart) -> Option<(u16, u16, u16)> {
        match part {
            SPart::InputVolume => return self.snap.volumes.map(|v| (v.0, 200, 100)),
            SPart::OutputVolume => return self.snap.volumes.map(|v| (v.1, 200, 100)),
            _ => {}
        }
        let a = self.snap.audio.as_ref()?;
        Some(match part {
            SPart::MicVolume => (a.input_percent, 200, 100),
            SPart::SpeakerVolume => (a.master_percent, 200, 100),
            SPart::Enhancement => (u16::from(a.strength), 100, 25),
            _ => return None,
        })
    }

    /// The value under `px` on a slider's track, drawn to its default
    /// within 2% of the range as egui's `default_slider` does while dragged.
    pub fn gauge_at(&self, part: SPart, px: f32) -> Option<u16> {
        let (x, _, w, _) = self.part_rect(part)?;
        let (_, max, home) = self.gauge(part)?;
        // A volume's whole bar is its track: steps of 5, drawn to 100%.
        if part.is_volume() {
            return Some(value::at(px, x, w));
        }
        let (left, right) = track(x, w);
        let max = f32::from(max);
        let v = ((px - left) / (right - left)).clamp(0.0, 1.0) * max;
        Some(if (v - f32::from(home)).abs() <= max * 0.02 {
            home
        } else {
            v.round() as u16
        })
    }

    pub(super) fn draw_slider(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        item: &Item,
        (x, y, w, _): Rect,
    ) -> Result<()> {
        let Some((value, max, home)) = self.gauge(item.part) else {
            return Ok(());
        };
        let enabled = self.enabled(item.part);
        if item.part.is_volume() {
            let active = self.pressed == Some(item.part)
                || (self.focus == Some(item.part) && !self.pointer_focus);
            return crate::fill_bar::draw(
                g,
                dc,
                (x, y, w, crate::fill_bar::HEIGHT),
                &item.text,
                value,
                self.hover == Some(item.part),
                active,
                enabled,
            );
        }
        let lit = enabled && (self.hover == Some(item.part) || self.pressed == Some(item.part));
        let label = g.layout(&gfx::wide(&item.text), &g.formats.dialog_note, w * 0.7)?;
        let brush = if enabled {
            &g.brushes.text
        } else {
            &g.brushes.muted
        };
        text::draw(dc, &label, x, y, brush);
        let shown = format!("{value}%");
        let v = g.layout(&gfx::wide(&shown), &g.formats.dialog_note, 1e6)?;
        let vw = gfx::metrics(&v).widthIncludingTrailingWhitespace;
        let accent = if item.part == SPart::Enhancement && enabled {
            g.solid(crate::theme::terracotta_bright())?
        } else {
            g.brushes.muted.clone()
        };
        text::draw(dc, &v, x + w - vw, y, &accent);
        let (left, right) = track(x, w);
        let cy = y + TRACK_Y;
        let span = right - left;
        fill_round(
            dc,
            rect(left, cy - 2.0, right, cy + 2.0),
            2.0,
            &g.brushes.border,
        );
        let at = left + span * f32::from(value) / f32::from(max);
        let fill = if enabled {
            crate::theme::terracotta()
        } else {
            crate::theme::text_muted()
        };
        fill_round(dc, rect(left, cy - 2.0, at, cy + 2.0), 2.0, &g.solid(fill)?);
        // The default's mark, where the knob is drawn to.
        let hx = left + span * f32::from(home) / f32::from(max);
        unsafe {
            dc.FillRectangle(
                &rect(hx - 0.5, cy - 7.0, hx + 0.5, cy + 7.0),
                &g.brushes.muted,
            );
            let knob = D2D1_ELLIPSE {
                point: windows_numerics::Vector2 { X: at, Y: cy },
                radiusX: 8.0,
                radiusY: 8.0,
            };
            dc.FillEllipse(
                &knob,
                &g.solid(if enabled {
                    crate::theme::action()
                } else {
                    crate::theme::text_muted()
                })?,
            );
            if lit {
                dc.DrawEllipse(
                    &knob,
                    &g.solid(crate::theme::terracotta_bright())?,
                    2.0,
                    None,
                );
            }
        }
        Ok(())
    }

    /// True when the waveform canvas can be clicked or dragged to seek.
    pub(super) fn can_scrub_meter(&self) -> bool {
        self.snap.audio.as_ref().is_some_and(|a| {
            a.recorded.is_some_and(|(_, silent)| !silent)
                && !matches!(a.mic, Mic::Preparing | Mic::Recording | Mic::Finishing)
        })
    }

    /// Maps a client X coordinate to a 0.0–0.99 playback fraction inside the
    /// drawn Multi-strata waveform bounds (accounting for horizontal padding).
    pub(super) fn meter_scrub_at(&self, x: f32) -> Option<f32> {
        let (mx, _, mw, _) = self.part_rect(SPart::Meter)?;
        let inner_w = (mw - 2.0 * WAVE_PAD_X).max(1.0);
        Some(((x - (mx + WAVE_PAD_X)) / inner_w).clamp(0.0, 0.99))
    }

    /// Unified Multi-strata Signal Drift waveform well: live flowing strata
    /// while recording, static scrubbable recorded contour with playhead once
    /// recorded, and a calm resting axis when idle. Also renders the right-
    /// aligned live status/clock readout above the well so 30 fps updates never
    /// need a relayout.
    pub(super) fn draw_meter(
        &self,
        g: &Gfx,
        dc: &ID2D1DeviceContext,
        (x, y, w, h): Rect,
    ) -> Result<()> {
        let Some(a) = &self.snap.audio else {
            return Ok(());
        };
        let has_playable = a.recorded.is_some_and(|(_, silent)| !silent);
        let is_silent = a.recorded.is_some_and(|(_, silent)| silent);
        let active_progress = self.scrub.unwrap_or(a.playback_progress);
        let show_playhead = self.scrub.is_some() || matches!(a.mic, Mic::Playing(_));
        // Live right-aligned clock / playback position readout in the reserved
        // sub-header corner directly above the waveform well.
        let readout = match a.mic {
            Mic::Recording => a.elapsed.clone(),
            Mic::Finishing => Some("Finishing\u{2026}".into()),
            _ if has_playable && show_playhead => a.recorded.map(|(total, _)| {
                format!(
                    "{} / {}",
                    format_clock(total * active_progress),
                    format_clock(total)
                )
            }),
            Mic::Ready | Mic::Processing if has_playable => {
                a.recorded.map(|(total, _)| format_clock(total))
            }
            _ => None,
        };
        if let Some(clock) = readout {
            let l = g.layout(&gfx::wide(&clock), &g.formats.direct_note, CLOCK_W)?;
            let m = gfx::metrics(&l);
            let cx = x + w - m.widthIncludingTrailingWhitespace;
            let (_, header_y, _, _) = self.client((0.0, self.audio_clock_y, 0.0, 0.0));
            let cy = header_y;
            let brush = if a.mic == Mic::Recording {
                &g.brushes.terracotta_bright
            } else {
                &g.brushes.muted
            };
            if a.mic == Mic::Recording {
                let dot = D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 {
                        X: cx - 8.0,
                        Y: cy + m.height / 2.0,
                    },
                    radiusX: 3.5,
                    radiusY: 3.5,
                };
                unsafe { dc.FillEllipse(&dot, &g.brushes.terracotta) };
            }
            text::draw(dc, &l, cx, cy, brush);
        }

        let well = rect(x, y, x + w, y + h);
        fill_round(
            dc,
            well,
            crate::theme::RADIUS,
            &g.solid(crate::theme::surface())?,
        );
        stroke_round(
            dc,
            well,
            crate::theme::RADIUS,
            &g.solid(if a.mic == Mic::Recording {
                crate::theme::terracotta()
            } else {
                crate::theme::border()
            })?,
        );
        let pad_x = WAVE_PAD_X;
        let pad_y = 10.0;
        let wave_rect = rect(x + pad_x, y + pad_y, x + w - pad_x, y + h - pad_y);

        if a.mic == Mic::Recording {
            let reduced = !crate::files::motion();
            let mut meter = self.strata.borrow_mut();
            let (frac, t) = meter.step(Instant::now(), reduced);
            crate::recording::draw_strata_wave(g, dc, wave_rect, &meter, frac, t)?;
        } else if has_playable {
            let peaks = if self.sample_mode && !a.enhanced_waveform.is_empty() {
                &a.enhanced_waveform
            } else if !a.natural_waveform.is_empty() {
                &a.natural_waveform
            } else {
                &a.enhanced_waveform
            };
            let seed = StrataSeed::from_waveform(peaks);
            let progress = if show_playhead { active_progress } else { 0.0 };
            crate::recording::draw_preview_strata(
                g,
                dc,
                wave_rect,
                peaks,
                progress,
                &seed,
                show_playhead,
            )?;
        } else {
            // Calm resting baseline + hint (or silent-recording error).
            let mid_y = y + h / 2.0;
            let axis = unsafe {
                dc.CreateSolidColorBrush(&gfx::color(crate::theme::text_muted(), 0.25), None)?
            };
            unsafe {
                dc.FillRectangle(
                    &rect(x + pad_x, mid_y - 0.75, x + w - pad_x, mid_y + 0.75),
                    &axis,
                );
            }
            let hint = match a.mic {
                Mic::Preparing => "Connecting to microphone\u{2026}",
                Mic::Finishing => "Finishing recording\u{2026}",
                _ if is_silent => "No audio detected. Check your microphone and try again.",
                _ => "Press Test microphone and speak a few words",
            };
            let l = g.layout(&gfx::wide(hint), &g.formats.direct_note, w - 24.0)?;
            let m = gfx::metrics(&l);
            let brush = if is_silent {
                &g.brushes.error
            } else {
                &g.brushes.muted
            };
            text::draw(
                dc,
                &l,
                x + (w - m.widthIncludingTrailingWhitespace) / 2.0,
                y + (h - m.height) / 2.0,
                brush,
            );
        }
        Ok(())
    }

    pub(super) fn draw_frames(&self, g: &Gfx, dc: &ID2D1DeviceContext) -> Result<()> {
        for &(r, border) in &self.frames {
            let (x, y, w, h) = self.client(r);
            let r = rect(x, y, x + w, y + h);
            fill_round(
                dc,
                r,
                crate::theme::RADIUS_CARD,
                &g.solid(crate::theme::blackout())?,
            );
            stroke_round(dc, r, crate::theme::RADIUS_CARD, &g.solid(border)?);
        }
        Ok(())
    }
}

impl App {
    /// Settings closed or Voice tab left: its tests end and choices are kept.
    pub(super) fn audio_closed(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_AUDIO);
        }
        if let Some(live) = &mut self.live {
            if !matches!(live.voice.microphone, MicrophoneState::Idle) {
                live.voice.stop_mic_test();
            }
            if live.voice.speaker_testing {
                live.voice.stop_speaker_test();
            }
            save_preferences(&live.voice.preferences);
        }
    }

    /// While recording or playing, feeds live strata levels and advances the playhead.
    pub fn audio_tick(&mut self) {
        if let Some(live) = &mut self.live {
            let now = Instant::now();
            live.voice.sample_input_meter(now);
            if matches!(live.voice.microphone, MicrophoneState::Recording(_))
                && let Some(s) = &self.settings
            {
                let loudness = voice_note::perceptual(live.voice.mic_raw_level());
                s.strata.borrow_mut().sample(loudness);
            }
        }
        self.audio_changed();
    }

    /// Voice changed: updates volatile animation fields (clock/playhead) in
    /// place without relayout, and only runs `settings_changed` when the layout
    /// snapshot structurally changed.
    pub fn audio_changed(&mut self) {
        let on_voice = self.settings.as_ref().is_some_and(|s| {
            s.page == Page::AudioTest || (s.page == Page::Settings && s.tab == Tab::Voice)
        });
        if !on_voice {
            return;
        }
        if let Some(live) = &self.live
            && let MicrophoneState::Playing { enhanced, .. } = live.voice.microphone
            && let Some(s) = &mut self.settings
        {
            s.sample_mode = enhanced;
        }
        let snap = self.settings_snapshot();
        let active_wave = snap
            .audio
            .as_ref()
            .is_some_and(|a| a.mic == Mic::Recording || matches!(a.mic, Mic::Playing(_)));
        let same_layout = self.settings.as_ref().is_some_and(|s| {
            s.snap.diagnostics == snap.diagnostics
                && s.snap.connection == snap.connection
                && s.snap.volumes == snap.volumes
                && match (&s.snap.audio, &snap.audio) {
                    (Some(old), Some(new)) => old.same_layout(new),
                    (None, None) => true,
                    _ => false,
                }
        });
        if !same_layout {
            self.settings_changed();
        } else if active_wave {
            if let Some(s) = &mut self.settings
                && let (Some(dst), Some(src)) = (&mut s.snap.audio, &snap.audio)
            {
                dst.elapsed = src.elapsed.clone();
                if s.scrub.is_none() {
                    dst.playback_progress = src.playback_progress;
                }
            }
            self.dirty.settings = true;
            self.need = true;
        }
    }

    /// The ~30 fps animation timer runs while recording or playing a sample.
    pub(super) fn arm_audio_timer(&self, active: bool) {
        unsafe {
            if active {
                SetTimer(Some(self.hwnd), TIMER_AUDIO, 33, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_AUDIO);
            }
        }
    }

    /// Moves a slider (a drag, or UI Automation's RangeValue); `done` keeps
    /// the choice once the drag ends.
    pub fn set_gauge(&mut self, part: SPart, value: u16, done: bool) {
        if !self.settings.as_ref().is_some_and(|s| s.enabled(part)) {
            return;
        }
        let Some(live) = &mut self.live else { return };
        let v = &mut live.voice;
        let (input, strength) = (
            v.preferences.input_percent,
            v.preferences.processing_strength,
        );
        match part {
            SPart::MicVolume | SPart::InputVolume => set_volume(v, true, value),
            SPart::SpeakerVolume | SPart::OutputVolume => set_volume(v, false, value),
            SPart::Enhancement if value.min(100) != u16::from(strength) => {
                v.set_input_processing(input, value.min(100) as u8);
            }
            _ => {}
        }
        if done {
            save_preferences(&live.voice.preferences);
        }
        self.settings_changed();
    }

    /// Clicks, Enter and UIA Invoke on the page's choices and buttons.
    pub(super) fn audio_activate(&mut self, part: SPart) {
        match part {
            SPart::Input(k) => return self.pick_device(true, k),
            SPart::Output(k) => return self.pick_device(false, k),
            _ => {}
        }
        let sample_mode = self.settings.as_ref().is_some_and(|s| s.sample_mode);
        let Some(live) = &mut self.live else { return };
        let v = &mut live.voice;
        match part {
            SPart::RefreshDevices => v.refresh_devices(),
            SPart::SpeakerTest if v.speaker_testing => v.stop_speaker_test(),
            SPart::SpeakerTest => v.start_speaker_test(),
            SPart::MicTest if matches!(v.microphone, MicrophoneState::Recording(_)) => {
                v.finish_mic_recording()
            }
            SPart::MicTest => {
                if let Some(s) = &mut self.settings {
                    *s.strata.borrow_mut() =
                        voice_note::StrataMeter::new(voice_note::StrataTheme::Prismatic);
                    s.sample_mode = false;
                }
                v.start_mic_test();
            }
            SPart::SamplePlay => match v.microphone {
                MicrophoneState::Playing { .. } => v.stop_mic_playback(),
                _ => v.play_mic_sample_from(sample_mode, 0.0),
            },
            SPart::Sample(enhanced) => {
                if let Some(s) = &mut self.settings {
                    s.sample_mode = enhanced;
                }
                let start = if matches!(v.microphone, MicrophoneState::Playing { .. }) {
                    let cur = v.mic_playback_progress();
                    if cur >= 0.98 { 0.0 } else { cur }
                } else {
                    0.0
                };
                v.play_mic_sample_from(enhanced, start);
            }
            _ => {}
        }
        self.settings_changed();
    }

    /// Pauses playback when the user starts dragging the waveform scrubber.
    pub(super) fn audio_scrub_start(&mut self, fraction: f32) {
        if let Some(live) = &mut self.live
            && matches!(live.voice.microphone, MicrophoneState::Playing { .. })
        {
            live.voice.pause_mic_playback_for_scrub(fraction);
        }
        self.dirty.settings = true;
        self.need = true;
    }

    /// Scrubs the unified waveform canvas at `fraction` (`0.0..=1.0`).
    pub(super) fn audio_seek(&mut self, fraction: f32) {
        let mode = self.settings.as_ref().is_some_and(|s| s.sample_mode);
        let Some(live) = &mut self.live else { return };
        if matches!(
            live.voice.microphone,
            MicrophoneState::Ready(_)
                | MicrophoneState::Playing { .. }
                | MicrophoneState::Processing(_)
        ) {
            let was_playing = matches!(live.voice.microphone, MicrophoneState::Playing { .. });
            live.voice.play_mic_sample_from(mode, fraction);
            if was_playing {
                if let Some(s) = &mut self.settings
                    && let Some(a) = &mut s.snap.audio
                {
                    a.playback_progress = fraction;
                }
                self.dirty.settings = true;
                self.need = true;
            } else {
                self.settings_changed();
            }
        }
    }

    /// The Audio test's or an account bar chevron's choice `k` of the
    /// microphones (`input`) or speakers: row `k` of `Voice::device_rows`,
    /// saved at once.
    pub(crate) fn pick_device(&mut self, input: bool, k: usize) {
        let Some(live) = &mut self.live else { return };
        let v = &mut live.voice;
        let Some((id, _)) = v.device_rows(input).into_iter().nth(k) else {
            return;
        };
        v.command(match (id, input) {
            (None, true) => VoiceOperation::DefaultInput,
            (None, false) => VoiceOperation::DefaultOutput,
            (Some(id), true) => VoiceOperation::Input(id),
            (Some(id), false) => VoiceOperation::Output(id),
        });
        save_preferences(&live.voice.preferences);
        self.dirty.sidebar = true;
        self.settings_changed();
    }
}
