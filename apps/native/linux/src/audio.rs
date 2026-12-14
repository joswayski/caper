//! Voice & audio panel embedded directly in Settings: Microphone and Speaker
//! pickers with volumes and inline speaker test, plus the unified Microphone
//! check studio with one Multi-strata Signal Drift waveform (shared with chat
//! voice messages) and an inline Natural / Enhanced A/B toggle. Choices save to
//! `audio-preferences-v1`. A child of `app`.

use super::{App, clear};
use crate::ui::label;
use caper_client::voice::{MicrophoneState, VoiceOperation};
use caper_client::voice_note::{self, StrataMeter, StrataSeed, StrataTheme};
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The desktop's key for device choices and volumes.
pub(super) const PREFERENCES: &str = "audio-preferences-v1";
/// ~30 fps redraw while recording (live strata) or playing (playhead).
const WAVE_TICK: Duration = Duration::from_millis(33);

pub(super) struct AudioDialog {
    window: gtk::Window,
    pickers: [Picker; 2],
    speaker_gain: gtk::Scale,
    microphone_gain: gtk::Scale,
    speaker_test: gtk::Button,
    speaker_error: gtk::Label,
    device_error: gtk::Label,
    refresh: gtk::Button,
    title: gtk::Label,
    elapsed: gtk::Label,
    strength: gtk::Scale,
    strength_value: gtk::Label,
    microphone_button: gtk::Button,
    wave: gtk::DrawingArea,
    wave_hint: gtk::Label,
    microphone_error: gtk::Label,
    transport_bar: gtk::Box,
    play_button: gtk::Button,
    duration_label: gtk::Label,
    natural_button: gtk::Button,
    enhanced_button: gtk::Button,
    silent_error: gtk::Label,
    sample_mode: Rc<Cell<bool>>,
    strata: Rc<RefCell<StrataMeter>>,
    /// Set while the panel itself moves a control, so its handler skips.
    syncing: Rc<Cell<bool>>,
    /// Animation timer, armed only while recording, playing, or testing speakers.
    meter_timer: RefCell<Option<glib::SourceId>>,
}

struct Picker {
    input: bool,
    list: gtk::DropDown,
    ids: RefCell<Vec<Option<String>>>,
    shown: RefCell<String>,
    hint: gtk::Label,
}

fn slider(min: f64, max: f64) -> gtk::Scale {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, 1.0);
    scale.set_draw_value(true);
    scale.set_value_pos(gtk::PositionType::Right);
    scale.set_digits(0);
    scale.set_hexpand(true);
    scale
}

impl App {
    /// The device menus' rows: the system default named for its device,
    /// with the Default tag, then every other device once.
    fn device_choices(&self, input: bool) -> Vec<(Option<String>, String)> {
        self.voice
            .borrow()
            .device_rows(input)
            .into_iter()
            .map(|(id, name)| {
                let label = match (&id, name) {
                    (None, Some(name)) => format!("{name} · Default"),
                    (None, None) => "System default".into(),
                    (Some(_), name) => name.unwrap_or_default(),
                };
                (id, label)
            })
            .collect()
    }

    /// Your Input volume or Output volume, 0–200%, on the saved preferences.
    pub(super) fn own_volume(self: &Rc<Self>, input: bool) -> gtk::Scale {
        let title = if input {
            "Input volume"
        } else {
            "Output volume"
        };
        let scale: gtk::Scale = crate::app::named("GtkScale", title);
        let preferences = self.voice.borrow().preferences.clone();
        let value = if input {
            preferences.input_percent
        } else {
            preferences.master_percent
        };
        scale.set_adjustment(&gtk::Adjustment::new(
            f64::from(value),
            0.0,
            200.0,
            1.0,
            10.0,
            0.0,
        ));
        scale.set_draw_value(true);
        scale.set_value_pos(gtk::PositionType::Right);
        scale.set_digits(0);
        scale.set_hexpand(true);
        let weak = Rc::downgrade(self);
        scale.connect_value_changed(move |scale| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let percent = scale.value().round() as u16;
            {
                let mut voice = app.voice.borrow_mut();
                if input {
                    let strength = voice.preferences.processing_strength;
                    voice.set_input_processing(percent, strength);
                } else {
                    voice.set_master_gain(percent);
                }
            }
            app.save_voice();
        });
        scale
    }

    /// Opens Settings directly on the Voice & audio category.
    pub(super) fn open_audio(self: &Rc<Self>) {
        self.open_settings_tab("voice");
    }

    /// Builds the unified Voice & audio panel for embedding in Settings.
    pub(super) fn build_audio_panel(self: &Rc<Self>, window: &gtk::Window) -> gtk::Box {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
        let syncing = Rc::new(Cell::new(false));
        let sample_mode = Rc::new(Cell::new(false));
        let strata = Rc::new(RefCell::new(StrataMeter::new(StrataTheme::Prismatic)));

        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let devices_title = label("Devices", &["settings-section"]);
        devices_title.set_hexpand(true);
        devices_title.set_xalign(0.0);
        header.append(&devices_title);
        let refresh = gtk::Button::with_label("Refresh devices");
        header.append(&refresh);
        root.append(&header);

        let columns = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        columns.set_homogeneous(true);
        let mut pickers = Vec::new();
        let mut gains = Vec::new();
        let speaker_test = gtk::Button::with_label("Test speakers");
        let speaker_error = label(
            "Couldn’t play test audio. Check your output device and try again.",
            &["error", "small"],
        );
        speaker_error.set_wrap(true);
        speaker_error.set_xalign(0.0);
        for input in [true, false] {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
            card.add_css_class("audio-panel");
            let kind = if input { "Microphone" } else { "Speaker" };
            let heading = label(kind, &["small", "strong"]);
            heading.set_xalign(0.0);
            card.append(&heading);
            let list = crate::app::named::<gtk::DropDown>("GtkDropDown", kind);
            list.set_model(Some(&gtk::StringList::new(&[])));
            card.append(&list);
            let hint = label("", &["muted", "small"]);
            hint.set_wrap(true);
            hint.set_xalign(0.0);
            card.append(&hint);
            let gain_title = if input {
                "Input volume"
            } else {
                "Output volume"
            };
            let gain_label = label(gain_title, &["muted", "small", "strong"]);
            gain_label.set_xalign(0.0);
            card.append(&gain_label);
            let gain = slider(0.0, 200.0);
            gain.set_value(f64::from(if input {
                self.voice.borrow().preferences.input_percent
            } else {
                self.voice.borrow().preferences.master_percent
            }));
            card.append(&gain);
            if !input {
                speaker_test.set_halign(gtk::Align::Start);
                card.append(&speaker_test);
                card.append(&speaker_error);
            }
            columns.append(&card);
            let weak = Rc::downgrade(self);
            let guard = syncing.clone();
            list.connect_selected_notify(move |list| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                if guard.get() {
                    return;
                }
                let id = app.audio.borrow().as_ref().and_then(|dialog| {
                    dialog.pickers[usize::from(!input)]
                        .ids
                        .borrow()
                        .get(list.selected() as usize)
                        .cloned()
                });
                let Some(id) = id else {
                    return;
                };
                app.voice.borrow_mut().command(match (input, id) {
                    (true, None) => VoiceOperation::DefaultInput,
                    (false, None) => VoiceOperation::DefaultOutput,
                    (true, Some(id)) => VoiceOperation::Input(id),
                    (false, Some(id)) => VoiceOperation::Output(id),
                });
                app.save_voice();
                app.render_audio();
            });
            let weak = Rc::downgrade(self);
            let guard = syncing.clone();
            gain.connect_value_changed(move |scale| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                if guard.get() {
                    return;
                }
                let percent = scale.value().round() as u16;
                {
                    let mut voice = app.voice.borrow_mut();
                    if input {
                        let strength = voice.preferences.processing_strength;
                        voice.set_input_processing(percent, strength);
                    } else {
                        voice.set_master_gain(percent);
                    }
                }
                app.save_voice_soon();
            });
            pickers.push(Picker {
                input,
                list,
                ids: RefCell::default(),
                shown: RefCell::default(),
                hint,
            });
            gains.push(gain);
        }
        root.append(&columns);
        let device_error = label("", &["error", "small"]);
        device_error.set_wrap(true);
        device_error.set_xalign(0.0);
        root.append(&device_error);

        // Unified Microphone check studio card.
        let studio = gtk::Box::new(gtk::Orientation::Vertical, 12);
        studio.add_css_class("audio-panel");
        studio.add_css_class("audio-studio");

        let studio_head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let studio_copy = gtk::Box::new(gtk::Orientation::Vertical, 2);
        studio_copy.set_hexpand(true);
        let title = label("Microphone check", &["strong"]);
        title.set_xalign(0.0);
        studio_copy.append(&title);
        let subtitle = label(
            "Only you can hear this. Compare Natural and Enhanced audio.",
            &["muted", "small"],
        );
        subtitle.set_wrap(true);
        subtitle.set_xalign(0.0);
        studio_copy.append(&subtitle);
        studio_head.append(&studio_copy);

        let elapsed = label("", &["strong"]);
        elapsed.set_valign(gtk::Align::Center);
        studio_head.append(&elapsed);

        let microphone_button = gtk::Button::with_label("Record test");
        microphone_button.add_css_class("primary");
        microphone_button.set_valign(gtk::Align::Center);
        studio_head.append(&microphone_button);
        studio.append(&studio_head);

        // One unified Multi-strata waveform stage (live + scrubbable playback).
        let wave_overlay = gtk::Overlay::new();
        wave_overlay.add_css_class("audio-wave-stage");
        let wave = gtk::DrawingArea::new();
        wave.set_content_height(84);
        wave.set_hexpand(true);
        wave_overlay.set_child(Some(&wave));
        let wave_hint = label(
            "Press Record test and speak a few words",
            &["muted", "small"],
        );
        wave_hint.set_halign(gtk::Align::Center);
        wave_hint.set_valign(gtk::Align::Center);
        wave_hint.set_can_target(false);
        wave_overlay.add_overlay(&wave_hint);
        studio.append(&wave_overlay);

        {
            let weak = Rc::downgrade(self);
            let mode_ref = sample_mode.clone();
            let strata_ref = strata.clone();
            wave.set_draw_func(move |_, cr, width, height| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let voice = app.voice.borrow();
                match &voice.microphone {
                    MicrophoneState::Recording(_) => {
                        let reduced =
                            gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
                        let mut meter = strata_ref.borrow_mut();
                        let (frac, t) = meter.step(Instant::now(), reduced);
                        crate::recording::draw_strata_cairo(cr, width, height, &meter, frac, t);
                    }
                    MicrophoneState::Ready(_)
                    | MicrophoneState::Playing { .. }
                    | MicrophoneState::Processing(_) => {
                        let enhanced = mode_ref.get();
                        let peaks = if enhanced && !voice.enhanced_waveform.is_empty() {
                            &voice.enhanced_waveform
                        } else if !voice.natural_waveform.is_empty() {
                            &voice.natural_waveform
                        } else {
                            &voice.enhanced_waveform
                        };
                        let seed = StrataSeed::from_waveform(peaks);
                        let progress =
                            if matches!(voice.microphone, MicrophoneState::Playing { .. }) {
                                voice.mic_playback_progress()
                            } else {
                                0.0
                            };
                        crate::recording::draw_preview_cairo(
                            cr, width, height, peaks, progress, &seed,
                        );
                    }
                    MicrophoneState::Idle | MicrophoneState::Preparing => {
                        let mid = f64::from(height) / 2.0;
                        cr.set_source_rgba(0.55, 0.62, 0.68, 0.25);
                        cr.set_line_width(1.5);
                        cr.move_to(12.0, mid);
                        cr.line_to(f64::from(width) - 12.0, mid);
                        let _ = cr.stroke();
                    }
                }
            });
        }
        {
            let click = gtk::GestureClick::new();
            let weak = Rc::downgrade(self);
            let mode_ref = sample_mode.clone();
            let wave_ref = wave.downgrade();
            click.connect_pressed(move |_, _, x, _| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let Some(area) = wave_ref.upgrade() else {
                    return;
                };
                let w = f64::from(area.width());
                if w <= 0.0 {
                    return;
                }
                let frac = (x / w).clamp(0.0, 0.99) as f32;
                {
                    let mut voice = app.voice.borrow_mut();
                    if matches!(
                        voice.microphone,
                        MicrophoneState::Ready(_) | MicrophoneState::Playing { .. }
                    ) {
                        voice.play_mic_sample_from(mode_ref.get(), frac);
                    }
                }
                app.render_audio();
            });
            wave.add_controller(click);
        }

        // Inline playback transport + segmented Natural | Enhanced switch.
        let transport_bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        transport_bar.set_visible(false);
        let play_button = gtk::Button::with_label("Play");
        play_button.add_css_class("primary");
        transport_bar.append(&play_button);
        let duration_label = label("", &["muted", "small"]);
        duration_label.set_hexpand(true);
        duration_label.set_xalign(0.0);
        transport_bar.append(&duration_label);

        let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        mode_box.add_css_class("audio-mode-switch");
        let natural_button = gtk::Button::with_label("Natural");
        let enhanced_button = gtk::Button::with_label("Enhanced");
        mode_box.append(&natural_button);
        mode_box.append(&enhanced_button);
        transport_bar.append(&mode_box);
        studio.append(&transport_bar);

        let silent_error = label(
            "No audio detected. Check your microphone and try again.",
            &["error", "small"],
        );
        silent_error.set_wrap(true);
        silent_error.set_xalign(0.0);
        silent_error.set_visible(false);
        studio.append(&silent_error);

        let microphone_error = label("", &["error", "small"]);
        microphone_error.set_wrap(true);
        microphone_error.set_xalign(0.0);
        studio.append(&microphone_error);

        // Integrated Voice enhancement slider inside the studio card.
        studio.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = label("Voice enhancement", &["small", "strong"]);
        name.set_hexpand(true);
        name.set_xalign(0.0);
        top.append(&name);
        let strength_value = label("", &["small", "strong", "accent"]);
        top.append(&strength_value);
        studio.append(&top);
        let strength = slider(0.0, 100.0);
        strength.set_draw_value(false);
        strength.set_value(f64::from(
            self.voice.borrow().preferences.processing_strength,
        ));
        studio.append(&strength);
        let ends = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let natural_end = label("Natural", &["muted", "small"]);
        natural_end.set_hexpand(true);
        natural_end.set_xalign(0.0);
        ends.append(&natural_end);
        ends.append(&label("Enhanced", &["muted", "small"]));
        studio.append(&ends);

        root.append(&studio);

        // Wire handlers.
        let weak = Rc::downgrade(self);
        let guard = syncing.clone();
        strength.connect_value_changed(move |scale| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if guard.get() {
                return;
            }
            let strength = scale.value().round() as u8;
            {
                let mut voice = app.voice.borrow_mut();
                let gain = voice.preferences.input_percent;
                voice.set_input_processing(gain, strength);
            }
            app.save_voice_soon();
            app.render_audio();
        });
        let weak = Rc::downgrade(self);
        let mode_ref = sample_mode.clone();
        let strata_ref = strata.clone();
        microphone_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                {
                    let mut voice = app.voice.borrow_mut();
                    if matches!(voice.microphone, MicrophoneState::Recording(_)) {
                        voice.finish_mic_recording();
                    } else {
                        *strata_ref.borrow_mut() = StrataMeter::new(StrataTheme::Prismatic);
                        mode_ref.set(false);
                        voice.start_mic_test();
                    }
                }
                app.render_audio();
            }
        });
        let weak = Rc::downgrade(self);
        let mode_ref = sample_mode.clone();
        play_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                {
                    let mut voice = app.voice.borrow_mut();
                    if matches!(voice.microphone, MicrophoneState::Playing { .. }) {
                        voice.stop_mic_playback();
                    } else {
                        voice.play_mic_sample_from(mode_ref.get(), 0.0);
                    }
                }
                app.render_audio();
            }
        });
        for (btn, enhanced) in [(&natural_button, false), (&enhanced_button, true)] {
            let weak = Rc::downgrade(self);
            let mode_ref = sample_mode.clone();
            btn.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    mode_ref.set(enhanced);
                    app.voice.borrow_mut().play_mic_sample_from(enhanced, 0.0);
                    app.render_audio();
                }
            });
        }
        let weak = Rc::downgrade(self);
        speaker_test.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                {
                    let mut voice = app.voice.borrow_mut();
                    if voice.speaker_testing {
                        voice.stop_speaker_test();
                    } else {
                        voice.start_speaker_test();
                    }
                }
                app.render_audio();
            }
        });
        let weak = Rc::downgrade(self);
        refresh.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().refresh_devices();
                app.render_audio();
            }
        });

        let mut pickers = pickers.into_iter();
        let mut gains = gains.into_iter();
        if let (Some(input), Some(output), Some(microphone_gain), Some(speaker_gain)) =
            (pickers.next(), pickers.next(), gains.next(), gains.next())
        {
            *self.audio.borrow_mut() = Some(AudioDialog {
                window: window.clone(),
                pickers: [input, output],
                speaker_gain,
                microphone_gain,
                speaker_test,
                speaker_error,
                device_error,
                refresh,
                title,
                elapsed,
                strength,
                strength_value,
                microphone_button,
                wave,
                wave_hint,
                microphone_error,
                transport_bar,
                play_button,
                duration_label,
                natural_button,
                enhanced_button,
                silent_error,
                sample_mode,
                strata,
                syncing,
                meter_timer: RefCell::default(),
            });
            self.render_audio();
        }
        root
    }

    /// Arms the ~30 fps animation timer while a mic or speaker test is active.
    fn ensure_audio_meter(self: &Rc<Self>, dialog: &AudioDialog) {
        let active = {
            let voice = self.voice.borrow();
            !matches!(voice.microphone, MicrophoneState::Idle) || voice.speaker_testing
        };
        if !active || dialog.meter_timer.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let own = dialog.window.downgrade();
        let id = glib::timeout_add_local(WAVE_TICK, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if app
                .audio
                .borrow()
                .as_ref()
                .is_none_or(|open| own.upgrade().is_none_or(|own| own != open.window))
            {
                return glib::ControlFlow::Break;
            }
            app.receive_reports();
            app.render_audio();
            let still_active = {
                let voice = app.voice.borrow();
                !matches!(voice.microphone, MicrophoneState::Idle) || voice.speaker_testing
            };
            if !still_active {
                if let Some(open) = app.audio.borrow().as_ref() {
                    *open.meter_timer.borrow_mut() = None;
                }
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        *dialog.meter_timer.borrow_mut() = Some(id);
    }

    /// Stops any active mic or speaker test without tearing down the panel.
    pub(super) fn stop_audio_tests(&self) {
        if let Some(dialog) = self.audio.borrow().as_ref()
            && let Some(id) = dialog.meter_timer.borrow_mut().take()
        {
            id.remove();
        }
        {
            let mut voice = self.voice.borrow_mut();
            if !matches!(voice.microphone, MicrophoneState::Idle) {
                voice.stop_mic_test();
            }
            if voice.speaker_testing {
                voice.stop_speaker_test();
            }
        }
        self.save_voice();
        self.prefs.flush();
    }

    /// Closing Settings tears down the embedded audio panel and ends any test.
    pub(super) fn close_audio(&self) {
        self.stop_audio_tests();
        let _ = self.audio.borrow_mut().take();
    }

    pub(super) fn render_audio(self: &Rc<Self>) {
        let audio = self.audio.borrow();
        let Some(dialog) = audio.as_ref() else {
            return;
        };
        let choices = [self.device_choices(true), self.device_choices(false)];
        let mut voice = self.voice.borrow_mut();
        voice.sample_input_meter(Instant::now());
        if matches!(voice.microphone, MicrophoneState::Recording(_)) {
            let loudness = voice_note::perceptual(voice.mic_raw_level());
            dialog.strata.borrow_mut().sample(loudness);
        }
        if let MicrophoneState::Playing { enhanced, .. } = voice.microphone {
            dialog.sample_mode.set(enhanced);
        }
        let capturing = matches!(
            voice.microphone,
            MicrophoneState::Preparing | MicrophoneState::Recording(_)
        );
        dialog.syncing.set(true);
        for picker in &dialog.pickers {
            let (preferred, devices) = if picker.input {
                (&voice.preferences.input, &voice.inputs)
            } else {
                (&voice.preferences.output, &voice.outputs)
            };
            let (mut ids, mut names): (Vec<_>, Vec<_>) =
                choices[usize::from(!picker.input)].iter().cloned().unzip();
            let selected = match voice.chosen_device_row(picker.input) {
                Some(index) => index,
                None => {
                    ids.push(preferred.clone());
                    names.push("Saved device (unavailable)".into());
                    ids.len() - 1
                }
            };
            let key = names.join("\n");
            if *picker.shown.borrow() != key {
                let model = gtk::StringList::new(&[]);
                for name in &names {
                    model.append(name);
                }
                picker.list.set_model(Some(&model));
                *picker.shown.borrow_mut() = key;
            }
            *picker.ids.borrow_mut() = ids;
            if picker.list.selected() != selected as u32 {
                picker.list.set_selected(selected as u32);
            }
            picker.list.set_sensitive(!capturing);
            picker
                .list
                .set_tooltip_text(capturing.then_some("Stop recording to change devices."));
            picker.hint.set_label(if !devices.is_empty() {
                ""
            } else if voice.refreshing_devices {
                "Finding devices…"
            } else {
                "No devices found. Check system audio settings."
            });
            picker.hint.set_visible(!picker.hint.label().is_empty());
        }
        let preferences = &voice.preferences;
        for (scale, value) in [
            (&dialog.microphone_gain, preferences.input_percent),
            (&dialog.speaker_gain, preferences.master_percent),
            (&dialog.strength, u16::from(preferences.processing_strength)),
        ] {
            if scale.value().round() as u16 != value {
                scale.set_value(f64::from(value));
            }
        }
        dialog
            .strength_value
            .set_label(&format!("{}%", preferences.processing_strength));
        dialog.syncing.set(false);
        dialog.refresh.set_sensitive(!voice.refreshing_devices);
        dialog.refresh.set_label(if voice.refreshing_devices {
            "Refreshing…"
        } else {
            "Refresh devices"
        });
        let device_error = voice.device_error.clone().unwrap_or_default();
        dialog.device_error.set_label(&device_error);
        dialog.device_error.set_visible(!device_error.is_empty());
        dialog.speaker_test.set_label(if voice.speaker_testing {
            "Stop speaker test"
        } else {
            "Test speakers"
        });
        dialog.speaker_error.set_visible(voice.speaker_failed);

        let state = voice.microphone.clone();
        let recording = match state {
            MicrophoneState::Recording(started) => Some(started),
            _ => None,
        };
        dialog.title.set_label(if recording.is_some() {
            "Recording…"
        } else {
            "Microphone check"
        });
        let elapsed_str = recording.map_or_else(String::new, |started| {
            format!("{:.1}s", started.elapsed().as_secs_f32().min(30.0))
        });
        dialog.elapsed.set_label(&elapsed_str);
        dialog.elapsed.set_visible(!elapsed_str.is_empty());
        dialog.strength.set_sensitive(recording.is_none());

        let has_clip = matches!(
            state,
            MicrophoneState::Ready(_)
                | MicrophoneState::Playing { .. }
                | MicrophoneState::Processing(_)
        );
        let (text, busy) = match state {
            MicrophoneState::Recording(_) => ("Stop recording", false),
            MicrophoneState::Preparing | MicrophoneState::Processing(_) => ("Preparing…", true),
            _ if has_clip => ("Record again", false),
            _ => ("Record test", false),
        };
        dialog.microphone_button.set_label(text);
        dialog.microphone_button.set_sensitive(!busy);

        let hint = match state {
            MicrophoneState::Preparing => "Connecting to microphone…",
            MicrophoneState::Idle => "Press Record test and speak a few words",
            _ => "",
        };
        dialog.wave_hint.set_label(hint);
        dialog.wave_hint.set_visible(!hint.is_empty());

        let microphone_error = voice.microphone_error.clone().unwrap_or_default();
        dialog.microphone_error.set_label(&microphone_error);
        dialog
            .microphone_error
            .set_visible(!microphone_error.is_empty());

        let (recorded, playing, processing) = match state {
            MicrophoneState::Ready(recorded) => (Some(recorded), false, false),
            MicrophoneState::Playing { recorded, .. } => (Some(recorded), true, false),
            MicrophoneState::Processing(recorded) => (Some(recorded), false, true),
            _ => (None, false, false),
        };
        dialog.transport_bar.set_visible(recorded.is_some());
        if let Some(recorded) = recorded {
            dialog
                .play_button
                .set_label(if playing { "Stop" } else { "Play" });
            dialog.play_button.set_sensitive(!processing);
            dialog
                .duration_label
                .set_label(&format!("{:.1}s", recorded.seconds));
            let mode = dialog.sample_mode.get();
            if !mode {
                dialog.natural_button.add_css_class("selected");
                dialog.enhanced_button.remove_css_class("selected");
            } else {
                dialog.natural_button.remove_css_class("selected");
                dialog.enhanced_button.add_css_class("selected");
            }
            dialog.enhanced_button.set_label(if processing {
                "Enhancing…"
            } else {
                "Enhanced"
            });
            dialog.enhanced_button.set_sensitive(!processing);
            dialog.silent_error.set_visible(recorded.silent);
        } else {
            dialog.silent_error.set_visible(false);
        }

        dialog.wave.queue_draw();
        drop(voice);
        self.ensure_audio_meter(dialog);
    }
}

/// Connection details or Audio diagnostics: a report that refreshes each
/// second while it shows.
pub(super) struct ReportDialog {
    pub(super) window: gtk::Window,
    connection: bool,
    body: gtk::Box,
    timer: RefCell<Option<glib::SourceId>>,
    copy: gtk::Button,
    copied: gtk::Label,
    report: RefCell<String>,
}

impl App {
    pub(super) fn open_report(self: &Rc<Self>, connection: bool) {
        if let Some(dialog) = self.report.borrow().as_ref()
            && dialog.connection == connection
        {
            dialog.window.present();
            return;
        }
        self.close_report();
        if connection {
            self.voice.borrow().set_watching_diagnostics(true);
        }
        let title = if connection {
            "Connection details"
        } else {
            "Audio diagnostics"
        };
        let window = gtk::Window::builder()
            .transient_for(&self.dialog_parent())
            .modal(true)
            .title(title)
            .default_width(500)
            .default_height(460)
            .build();
        window.add_css_class("caper");
        window.add_css_class("dialog");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        root.add_css_class("dialog-body");
        root.append(&label(title, &["dialog-title"]));
        let note = label(
            "Local diagnostics only. No audio, device identifiers, or credentials. Nothing is uploaded.",
            &["muted", "small"],
        );
        note.set_wrap(true);
        root.append(&note);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&body)
            .build();
        root.append(&scroll);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let copy = gtk::Button::with_label(if connection {
            "Copy details"
        } else {
            "Copy diagnostics"
        });
        let copied = label("", &["muted", "small"]);
        actions.append(&copy);
        actions.append(&copied);
        root.append(&actions);
        window.set_child(Some(&root));

        let weak = Rc::downgrade(self);
        copy.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if let Some(dialog) = app.report.borrow().as_ref() {
                let text = dialog.report.borrow().clone();
                if !text.is_empty()
                    && let Some(display) = gtk::gdk::Display::default()
                {
                    display.clipboard().set_text(&text);
                    dialog.copied.set_label("Copied.");
                }
            }
        });
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.close_report();
            }
            glib::Propagation::Stop
        });
        let keys = gtk::EventControllerKey::new();
        let weak = window.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape
                && let Some(window) = weak.upgrade()
            {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);

        let weak = Rc::downgrade(self);
        let own = window.downgrade();
        let timer = glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if app
                .report
                .borrow()
                .as_ref()
                .is_none_or(|open| own.upgrade().is_none_or(|own| own != open.window))
            {
                return glib::ControlFlow::Break;
            }
            app.render_report();
            glib::ControlFlow::Continue
        });
        *self.report.borrow_mut() = Some(ReportDialog {
            window: window.clone(),
            connection,
            body,
            timer: RefCell::new(Some(timer)),
            copy,
            copied,
            report: RefCell::default(),
        });
        self.render_report();
        window.present();
    }

    pub(super) fn close_report(&self) {
        let Some(dialog) = self.report.borrow_mut().take() else {
            return;
        };
        if let Some(id) = dialog.timer.borrow_mut().take() {
            id.remove();
        }
        if dialog.connection {
            self.voice.borrow().set_watching_diagnostics(false);
        }
        dialog.window.destroy();
    }

    pub(super) fn render_report(&self) {
        let report = self.report.borrow();
        let Some(dialog) = report.as_ref() else {
            return;
        };
        clear(&dialog.body);
        let voice = self.voice.borrow();
        if dialog.connection {
            if let Some(report) = voice.connection_report() {
                *dialog.report.borrow_mut() = report;
                dialog.copy.set_sensitive(true);
            } else {
                dialog.report.borrow_mut().clear();
                dialog.copy.set_sensitive(false);
            }
            let rows = voice.connection_summary();
            if rows.is_empty() {
                dialog
                    .body
                    .append(&label("Join voice to see connection details.", &["muted"]));
                return;
            }
            for (name, value) in rows {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let name = label(name, &["muted", "small"]);
                name.set_hexpand(true);
                name.set_xalign(0.0);
                row.append(&name);
                let value = label(&value, &["small", "strong"]);
                value.set_selectable(true);
                row.append(&value);
                dialog.body.append(&row);
            }
            return;
        }
        let text = voice.audio_diagnostics();
        dialog.copy.set_sensitive(text.is_some());
        if let Some(text) = text {
            *dialog.report.borrow_mut() = text.clone();
            let view = label(&text, &["small", "mono"]);
            view.set_selectable(true);
            view.set_wrap(true);
            dialog.body.append(&view);
        } else {
            dialog.report.borrow_mut().clear();
            dialog.body.append(&label(
                "Join voice or record a microphone check to see audio diagnostics.",
                &["muted"],
            ));
        }
    }
}
