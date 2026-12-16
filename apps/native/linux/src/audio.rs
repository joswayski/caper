//! Voice & audio panel embedded directly in Settings: Microphone and Speaker
//! pickers with volumes and inline speaker test, plus the unified Microphone
//! check studio with one Multi-strata Signal Drift waveform (shared with chat
//! voice messages) and an inline Natural / Enhanced A/B toggle. Choices save to
//! `audio-preferences-v1`. A child of `app`.

use super::{App, clear};
use crate::images::Icon;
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
    elapsed: gtk::Label,
    strength: gtk::Scale,
    strength_value: gtk::Label,
    microphone_button: gtk::Button,
    wave: gtk::DrawingArea,
    wave_hint: gtk::Label,
    microphone_error: gtk::Label,
    controls_hint: gtk::Label,
    play_button: gtk::Button,
    mode_box: gtk::Box,
    natural_button: gtk::Button,
    enhanced_button: gtk::Button,
    sample_mode: Rc<Cell<bool>>,
    scrubbing: Rc<Cell<Option<f32>>>,
    strata: Rc<RefCell<StrataMeter>>,
    /// Set while the panel itself moves a control, so its handler skips.
    syncing: Rc<Cell<bool>>,
    /// Animation timer, armed only while recording, playing, or testing speakers.
    meter_timer: RefCell<Option<glib::SourceId>>,
    /// Last rendered button face keys so 30 fps ticks don't rebuild widget children.
    speaker_face: RefCell<String>,
    mic_face: RefCell<String>,
    play_face: RefCell<String>,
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

    fn set_audio_button(
        &self,
        button: &gtk::Button,
        cache: &RefCell<String>,
        icon: Option<(Icon, &str, i32)>,
        text: &str,
    ) {
        let key = format!(
            "{}|{text}",
            icon.map(|(i, c, s)| format!("{i:?}:{c}:{s}"))
                .unwrap_or_default()
        );
        if *cache.borrow() == key {
            return;
        }
        *cache.borrow_mut() = key;
        if let Some((icon, color, size)) = icon {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            row.set_halign(gtk::Align::Center);
            row.append(&self.images.icon_image(icon, color, size));
            row.append(&gtk::Label::new(Some(text)));
            button.set_child(Some(&row));
        } else {
            button.set_label(text);
        }
    }

    /// Builds the unified Voice & audio panel for embedding in Settings.
    pub(super) fn build_audio_panel(self: &Rc<Self>, window: &gtk::Window) -> gtk::Box {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
        let syncing = Rc::new(Cell::new(false));
        let sample_mode = Rc::new(Cell::new(false));
        let scrubbing: Rc<Cell<Option<f32>>> = Rc::new(Cell::new(None));
        let strata = Rc::new(RefCell::new(StrataMeter::new(StrataTheme::Prismatic)));

        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let devices_title = label("Devices", &["settings-section"]);
        devices_title.set_hexpand(true);
        devices_title.set_xalign(0.0);
        header.append(&devices_title);
        let refresh = gtk::Button::with_label("Refresh devices");
        refresh.set_width_request(132);
        header.append(&refresh);
        root.append(&header);

        let columns = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        columns.set_homogeneous(true);
        let mut pickers = Vec::new();
        let mut gains = Vec::new();
        let speaker_test = gtk::Button::with_label("Test speakers");
        speaker_test.set_valign(gtk::Align::Start);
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

        // Unified Sound check card (Speaker test + Microphone check + Voice enhancement).
        let studio = gtk::Box::new(gtk::Orientation::Vertical, 12);
        studio.add_css_class("audio-panel");
        studio.add_css_class("audio-studio");

        let studio_head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let studio_copy = gtk::Box::new(gtk::Orientation::Vertical, 2);
        studio_copy.set_hexpand(true);
        let title = label("Sound check", &["strong"]);
        title.set_xalign(0.0);
        studio_copy.append(&title);
        let subtitle = label(
            "Only you can hear this. Test your speakers or compare Natural and Enhanced mic audio.",
            &["muted", "small"],
        );
        subtitle.set_wrap(true);
        subtitle.set_xalign(0.0);
        studio_copy.append(&subtitle);
        studio_head.append(&studio_copy);
        studio_head.append(&speaker_test);
        studio.append(&studio_head);
        studio.append(&speaker_error);

        studio.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let mic_head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let mic_label = label("Microphone check", &["small", "strong"]);
        mic_label.set_hexpand(true);
        mic_label.set_xalign(0.0);
        mic_head.append(&mic_label);
        let elapsed = label("", &["muted", "small"]);
        elapsed.set_valign(gtk::Align::Center);
        elapsed.set_xalign(1.0);
        elapsed.set_width_request(84);
        mic_head.append(&elapsed);
        studio.append(&mic_head);

        // One unified Multi-strata waveform stage (live + scrubbable playback).
        let wave_overlay = gtk::Overlay::new();
        wave_overlay.add_css_class("audio-wave-stage");
        let wave = gtk::DrawingArea::new();
        wave.set_content_height(84);
        wave.set_hexpand(true);
        wave_overlay.set_child(Some(&wave));
        let wave_hint = label("Press Mic test and speak a few words", &["muted", "small"]);
        wave_hint.set_halign(gtk::Align::Center);
        wave_hint.set_valign(gtk::Align::Center);
        wave_hint.set_can_target(false);
        wave_overlay.add_overlay(&wave_hint);
        studio.append(&wave_overlay);

        {
            let weak = Rc::downgrade(self);
            let mode_ref = sample_mode.clone();
            let scrub_ref = scrubbing.clone();
            let strata_ref = strata.clone();
            wave.set_draw_func(move |_, cr, width, height| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let voice = app.voice.borrow();
                let draw_resting = || {
                    let mid = f64::from(height) / 2.0;
                    cr.set_source_rgba(0.55, 0.62, 0.68, 0.25);
                    cr.set_line_width(1.5);
                    cr.move_to(12.0, mid);
                    cr.line_to(f64::from(width) - 12.0, mid);
                    let _ = cr.stroke();
                };
                match &voice.microphone {
                    MicrophoneState::Recording(_) => {
                        let reduced =
                            gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
                        let mut meter = strata_ref.borrow_mut();
                        let (frac, t) = meter.step(Instant::now(), reduced);
                        super::recording::draw_strata_cairo(cr, width, height, &meter, frac, t);
                    }
                    MicrophoneState::Ready(rec)
                    | MicrophoneState::Playing { recorded: rec, .. }
                    | MicrophoneState::Processing(rec) => {
                        if rec.silent {
                            draw_resting();
                            return;
                        }
                        let enhanced = mode_ref.get();
                        let peaks = if enhanced && !voice.enhanced_waveform.is_empty() {
                            &voice.enhanced_waveform
                        } else if !voice.natural_waveform.is_empty() {
                            &voice.natural_waveform
                        } else {
                            &voice.enhanced_waveform
                        };
                        let seed = StrataSeed::from_waveform(peaks);
                        let scrub = scrub_ref.get();
                        let playing = matches!(voice.microphone, MicrophoneState::Playing { .. });
                        let show_playhead = scrub.is_some() || playing;
                        let progress = scrub.unwrap_or_else(|| {
                            if playing {
                                voice.mic_playback_progress()
                            } else {
                                0.0
                            }
                        });
                        super::recording::draw_preview_cairo(
                            cr,
                            width,
                            height,
                            peaks,
                            progress,
                            &seed,
                            show_playhead,
                        );
                    }
                    MicrophoneState::Idle
                    | MicrophoneState::Preparing
                    | MicrophoneState::Finishing => {
                        draw_resting();
                    }
                }
            });
        }
        {
            let frac_at = {
                let wave_ref = wave.downgrade();
                Rc::new(move |x: f64| -> Option<f32> {
                    let area = wave_ref.upgrade()?;
                    let w = f64::from(area.width());
                    if w <= 0.0 {
                        return None;
                    }
                    Some((x / w).clamp(0.0, 0.99) as f32)
                })
            };
            let drag = gtk::GestureDrag::new();
            let origin = Rc::new(Cell::new(0.0f64));
            {
                let weak = Rc::downgrade(self);
                let scrub_ref = scrubbing.clone();
                let origin_begin = origin.clone();
                let frac_begin = frac_at.clone();
                drag.connect_drag_begin(move |_, x, _| {
                    origin_begin.set(x);
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    let Some(frac) = frac_begin(x) else {
                        return;
                    };
                    let can_scrub = {
                        let mut voice = app.voice.borrow_mut();
                        let ok = match voice.microphone {
                            MicrophoneState::Ready(rec)
                            | MicrophoneState::Playing { recorded: rec, .. }
                            | MicrophoneState::Processing(rec) => !rec.silent,
                            _ => false,
                        };
                        if ok && matches!(voice.microphone, MicrophoneState::Playing { .. }) {
                            voice.pause_mic_playback_for_scrub(frac);
                        }
                        ok
                    };
                    if can_scrub {
                        scrub_ref.set(Some(frac));
                        app.render_audio();
                    }
                });
            }
            {
                let weak = Rc::downgrade(self);
                let scrub_ref = scrubbing.clone();
                let origin_update = origin.clone();
                let frac_update = frac_at.clone();
                drag.connect_drag_update(move |_, dx, _| {
                    if scrub_ref.get().is_none() {
                        return;
                    }
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    if let Some(frac) = frac_update(origin_update.get() + dx) {
                        scrub_ref.set(Some(frac));
                        app.render_audio();
                    }
                });
            }
            {
                let weak = Rc::downgrade(self);
                let mode_ref = sample_mode.clone();
                let scrub_ref = scrubbing.clone();
                let origin_end = origin.clone();
                let frac_end = frac_at.clone();
                drag.connect_drag_end(move |_, dx, _| {
                    let Some(prev) = scrub_ref.take() else {
                        return;
                    };
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    let frac = frac_end(origin_end.get() + dx).unwrap_or(prev);
                    {
                        let mut voice = app.voice.borrow_mut();
                        if matches!(
                            voice.microphone,
                            MicrophoneState::Ready(_)
                                | MicrophoneState::Playing { .. }
                                | MicrophoneState::Processing(_)
                        ) {
                            voice.play_mic_sample_from(mode_ref.get(), frac);
                        }
                    }
                    app.render_audio();
                });
            }
            wave.add_controller(drag);
        }

        // Fixed-height controls bar: always visible so switching between idle,
        // recording, and playback causes zero layout shift.
        let controls_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let play_button = gtk::Button::with_label("Play");
        play_button.add_css_class("primary");
        play_button.set_visible(false);
        controls_bar.append(&play_button);

        let microphone_button = gtk::Button::with_label("Mic test");
        microphone_button.add_css_class("primary");
        microphone_button.set_valign(gtk::Align::Center);
        controls_bar.append(&microphone_button);

        let controls_spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        controls_spacer.set_hexpand(true);
        controls_bar.append(&controls_spacer);

        let controls_hint = label("Up to 30s", &["muted", "small"]);
        controls_hint.set_valign(gtk::Align::Center);
        controls_bar.append(&controls_hint);

        let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        mode_box.add_css_class("audio-mode-switch");
        mode_box.set_visible(false);
        let natural_button = gtk::Button::with_label("Natural");
        let enhanced_button = gtk::Button::with_label("Enhanced");
        mode_box.append(&natural_button);
        mode_box.append(&enhanced_button);
        controls_bar.append(&mode_box);
        studio.append(&controls_bar);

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
        let enhance_desc = label(
            "Cuts low rumble, evens out volume, and boosts vocal clarity.",
            &["muted", "small"],
        );
        enhance_desc.set_wrap(true);
        enhance_desc.set_xalign(0.0);
        studio.append(&enhance_desc);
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
        let scrub_ref = scrubbing.clone();
        let strata_ref = strata.clone();
        microphone_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                scrub_ref.set(None);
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
                    {
                        let mut voice = app.voice.borrow_mut();
                        let start = if matches!(voice.microphone, MicrophoneState::Playing { .. }) {
                            let cur = voice.mic_playback_progress();
                            if cur >= 0.98 { 0.0 } else { cur }
                        } else {
                            0.0
                        };
                        voice.play_mic_sample_from(enhanced, start);
                    }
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
                elapsed,
                strength,
                strength_value,
                microphone_button,
                wave,
                wave_hint,
                microphone_error,
                controls_hint,
                play_button,
                mode_box,
                natural_button,
                enhanced_button,
                sample_mode,
                scrubbing,
                strata,
                syncing,
                meter_timer: RefCell::default(),
                speaker_face: RefCell::default(),
                mic_face: RefCell::default(),
                play_face: RefCell::default(),
            });
            self.render_audio();
        }
        root
    }

    /// Arms the ~30 fps animation timer only while recording or playing back.
    fn ensure_audio_meter(self: &Rc<Self>, dialog: &AudioDialog) {
        let active = {
            let voice = self.voice.borrow();
            matches!(
                voice.microphone,
                MicrophoneState::Recording(_) | MicrophoneState::Playing { .. }
            )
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
                matches!(
                    voice.microphone,
                    MicrophoneState::Recording(_) | MicrophoneState::Playing { .. }
                )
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
            MicrophoneState::Preparing | MicrophoneState::Recording(_) | MicrophoneState::Finishing
        );
        dialog.syncing.set(true);
        for picker in &dialog.pickers {
            let (preferred, devices, default_name) = if picker.input {
                (
                    &voice.preferences.input,
                    &voice.inputs,
                    &voice.default_input,
                )
            } else {
                (
                    &voice.preferences.output,
                    &voice.outputs,
                    &voice.default_output,
                )
            };
            let has_devices = !devices.is_empty() || default_name.is_some();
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
            picker
                .hint
                .set_label(if has_devices || voice.device_error.is_some() {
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
        self.set_audio_button(
            &dialog.speaker_test,
            &dialog.speaker_face,
            Some(if voice.speaker_testing {
                (Icon::Square, "#77a659", 11)
            } else {
                (Icon::Volume, "#f4f4f6", 14)
            }),
            if voice.speaker_testing {
                "Stop test"
            } else {
                "Test speakers"
            },
        );
        dialog.speaker_error.set_visible(voice.speaker_failed);

        let state = voice.microphone.clone();
        let scrub = dialog.scrubbing.get();
        let progress = scrub.unwrap_or_else(|| voice.mic_playback_progress());
        let format_clock = |secs: f32| {
            let whole = secs.max(0.0).round() as u32;
            format!("{}:{:02}", whole / 60, whole % 60)
        };
        let recording = match state {
            MicrophoneState::Recording(started) => Some(started),
            _ => None,
        };
        let (recorded, playing) = match state {
            MicrophoneState::Ready(recorded) | MicrophoneState::Processing(recorded) => {
                (Some(recorded), false)
            }
            MicrophoneState::Playing { recorded, .. } => (Some(recorded), true),
            _ => (None, false),
        };
        let has_playable = recorded.is_some_and(|r| !r.silent);
        let is_silent = recorded.is_some_and(|r| r.silent);
        let elapsed_str = match &state {
            MicrophoneState::Recording(started) => {
                format!("{:.1}s", started.elapsed().as_secs_f32().min(30.0))
            }
            MicrophoneState::Finishing => "Finishing…".into(),
            _ if has_playable && (playing || scrub.is_some()) => recorded
                .map(|r| {
                    format!(
                        "{} / {}",
                        format_clock(r.seconds * progress),
                        format_clock(r.seconds)
                    )
                })
                .unwrap_or_default(),
            MicrophoneState::Ready(recorded) | MicrophoneState::Processing(recorded)
                if !recorded.silent =>
            {
                format_clock(recorded.seconds)
            }
            _ => String::new(),
        };
        dialog.elapsed.set_label(&elapsed_str);
        dialog.strength.set_sensitive(!matches!(
            state,
            MicrophoneState::Recording(_) | MicrophoneState::Finishing
        ));

        let (text, busy, mic_icon) = match state {
            MicrophoneState::Recording(_) => {
                ("Stop recording", false, Some((Icon::Square, "#f4f4f6", 11)))
            }
            MicrophoneState::Preparing => ("Connecting…", true, None),
            MicrophoneState::Finishing => ("Finishing…", true, None),
            _ if has_playable => (
                "Record again",
                false,
                Some((Icon::RotateCcw, "#f4f4f6", 13)),
            ),
            _ if is_silent => (
                "Record again",
                false,
                Some((Icon::RotateCcw, "#090a0c", 13)),
            ),
            _ => ("Mic test", false, Some((Icon::Mic, "#090a0c", 14))),
        };
        self.set_audio_button(&dialog.microphone_button, &dialog.mic_face, mic_icon, text);
        dialog.microphone_button.set_sensitive(!busy);
        if has_playable {
            dialog.microphone_button.remove_css_class("primary");
            dialog.microphone_button.remove_css_class("danger");
        } else if recording.is_some() {
            dialog.microphone_button.remove_css_class("primary");
            dialog.microphone_button.add_css_class("danger");
        } else {
            dialog.microphone_button.remove_css_class("danger");
            dialog.microphone_button.add_css_class("primary");
        }

        let hint = match state {
            MicrophoneState::Preparing => "Connecting to microphone…",
            MicrophoneState::Finishing => "Finishing recording…",
            MicrophoneState::Idle => "Press Mic test and speak a few words",
            _ if is_silent => "No audio detected. Check your microphone and try again.",
            _ => "",
        };
        dialog.wave_hint.set_label(hint);
        dialog.wave_hint.set_visible(!hint.is_empty());
        if is_silent {
            dialog.wave_hint.add_css_class("error");
            dialog.wave_hint.remove_css_class("muted");
        } else {
            dialog.wave_hint.remove_css_class("error");
            dialog.wave_hint.add_css_class("muted");
        }
        dialog
            .wave
            .set_cursor_from_name(has_playable.then_some("pointer"));

        let microphone_error = voice.microphone_error.clone().unwrap_or_default();
        dialog.microphone_error.set_label(&microphone_error);
        dialog
            .microphone_error
            .set_visible(!microphone_error.is_empty());

        dialog.play_button.set_visible(has_playable);
        dialog.mode_box.set_visible(has_playable);
        dialog.controls_hint.set_visible(!has_playable);
        if !has_playable {
            dialog.controls_hint.set_label("Up to 30s");
        }
        if has_playable {
            self.set_audio_button(
                &dialog.play_button,
                &dialog.play_face,
                Some(if playing {
                    (Icon::Square, "#090a0c", 11)
                } else {
                    (Icon::PlayFilled, "#090a0c", 13)
                }),
                if playing { "Stop" } else { "Play" },
            );
            dialog.play_button.set_sensitive(true);
            let mode = dialog.sample_mode.get();
            if !mode {
                dialog.natural_button.add_css_class("selected");
                dialog.enhanced_button.remove_css_class("selected");
            } else {
                dialog.natural_button.remove_css_class("selected");
                dialog.enhanced_button.add_css_class("selected");
            }
            dialog.enhanced_button.set_label("Enhanced");
            dialog.enhanced_button.set_sensitive(true);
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
            if own.upgrade().is_some_and(|w| w.is_active()) {
                app.render_report();
            }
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

    /// The account bar's Input Options or Output Options: the device in
    /// use, the others, Refresh devices and the volumes.
    pub(super) fn device_menu(self: &Rc<Self>, input: bool, anchor: &gtk::Button) {
        self.voice.borrow_mut().refresh_devices();
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        body.set_size_request(240, -1);
        body.set_margin_start(6);
        body.set_margin_end(6);
        body.set_margin_top(6);
        body.set_margin_bottom(6);
        popover.set_child(Some(&body));
        self.fill_device_menu(input, &body, &popover);
        let (weak, menu, list) = (Rc::downgrade(self), popover.clone(), body.clone());
        let shown = Rc::new(RefCell::new(self.device_key(input)));
        glib::timeout_add_local(Duration::from_millis(250), move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !menu.is_visible() {
                return glib::ControlFlow::Break;
            }
            app.receive_reports();
            let key = app.device_key(input);
            if *shown.borrow() != key {
                *shown.borrow_mut() = key;
                clear(&list);
                app.fill_device_menu(input, &list, &menu);
            }
            glib::ControlFlow::Continue
        });
        let prefs_flush = self.prefs.clone();
        popover.connect_closed(move |_| prefs_flush.flush());
        super::popup(&popover, anchor.upcast_ref());
    }

    fn device_key(&self, input: bool) -> String {
        let voice = self.voice.borrow();
        format!(
            "{:?}|{:?}|{:?}|{}|{:?}|{:?}|{}",
            if input { &voice.inputs } else { &voice.outputs },
            if input {
                &voice.preferences.input
            } else {
                &voice.preferences.output
            },
            if input {
                &voice.default_input
            } else {
                &voice.default_output
            },
            voice.refreshing_devices,
            voice.device_error,
            voice.microphone,
            voice.speaker_testing,
        )
    }

    fn fill_device_menu(self: &Rc<Self>, input: bool, body: &gtk::Box, popover: &gtk::Popover) {
        let voice = self.voice.borrow();
        if matches!(
            voice.microphone,
            MicrophoneState::Preparing | MicrophoneState::Recording(_) | MicrophoneState::Finishing
        ) {
            body.append(&label("Stop recording to change devices.", &["small"]));
            return;
        }
        body.append(&label(
            if input { "Microphone" } else { "Audio output" },
            &["muted", "small", "strong"],
        ));
        let has_devices = if input {
            !voice.inputs.is_empty() || voice.default_input.is_some()
        } else {
            !voice.outputs.is_empty() || voice.default_output.is_some()
        };
        let refreshing = voice.refreshing_devices;
        let error = voice.device_error.clone();
        let preferences = voice.preferences.clone();
        drop(voice);
        let mut group: Option<gtk::CheckButton> = None;
        let chosen = self.voice.borrow().chosen_device_row(input);
        for (row, (id, name)) in self.device_choices(input).into_iter().enumerate() {
            let choice = crate::app::named::<gtk::CheckButton>("GtkCheckButton", &name);
            choice.set_label(Some(&name));
            if let Some(child) = choice.last_child().and_downcast::<gtk::Label>() {
                child.set_ellipsize(gtk::pango::EllipsizeMode::End);
                child.set_max_width_chars(30);
            }
            choice.set_tooltip_text(Some(&name));
            match &group {
                Some(first) => choice.set_group(Some(first)),
                None => group = Some(choice.clone()),
            }
            choice.set_active(chosen == Some(row));
            let (weak, menu) = (Rc::downgrade(self), popover.clone());
            choice.connect_toggled(move |choice| {
                if !choice.is_active() {
                    return;
                }
                let Some(app) = weak.upgrade() else {
                    return;
                };
                app.voice.borrow_mut().command(match (input, id.clone()) {
                    (true, None) => VoiceOperation::DefaultInput,
                    (false, None) => VoiceOperation::DefaultOutput,
                    (true, Some(id)) => VoiceOperation::Input(id),
                    (false, Some(id)) => VoiceOperation::Output(id),
                });
                app.save_voice();
                menu.popdown();
            });
            body.append(&choice);
        }
        if !has_devices && error.is_none() {
            if refreshing {
                body.append(&label("Finding devices…", &["muted", "small"]));
            } else {
                let none = label(
                    "No devices found. Check system audio settings.",
                    &["muted", "small"],
                );
                none.set_wrap(true);
                body.append(&none);
            }
        }
        if let Some(error) = error {
            let text = label(&error, &["error", "small"]);
            text.set_wrap(true);
            body.append(&text);
        }
        let refresh = gtk::Button::with_label("Refresh devices");
        refresh.set_sensitive(!refreshing);
        refresh.set_halign(gtk::Align::Start);
        let weak = Rc::downgrade(self);
        refresh.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.voice.borrow_mut().refresh_devices();
            }
        });
        body.append(&refresh);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let sliders: &[(&str, u16, f64)] = if input {
            &[
                ("Input volume", preferences.input_percent, 200.0),
                (
                    "Voice processing",
                    u16::from(preferences.processing_strength),
                    100.0,
                ),
            ]
        } else {
            &[("Output volume", preferences.master_percent, 200.0)]
        };
        for (index, (title, value, max)) in sliders.iter().copied().enumerate() {
            body.append(&label(title, &["small", "strong"]));
            let scale = slider(0.0, max);
            scale.set_value(f64::from(value));
            let weak = Rc::downgrade(self);
            scale.connect_value_changed(move |scale| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let value = scale.value().round() as u16;
                {
                    let mut voice = app.voice.borrow_mut();
                    let preferences = voice.preferences.clone();
                    match (input, index) {
                        (false, _) => voice.set_master_gain(value),
                        (true, 0) => {
                            voice.set_input_processing(value, preferences.processing_strength)
                        }
                        (true, _) => {
                            voice.set_input_processing(preferences.input_percent, value as u8)
                        }
                    }
                }
                app.save_voice_soon();
            });
            body.append(&scale);
        }
    }

    pub(super) fn render_report(&self) {
        let report = self.report.borrow();
        let Some(dialog) = report.as_ref() else {
            return;
        };
        clear(&dialog.body);
        let voice = self.voice.borrow();
        if dialog.connection {
            match &voice.diagnostics {
                Some((stats, _)) => {
                    let conn = caper_client::voice::ConnectionReport::new(
                        voice.join_times.as_ref(),
                        stats,
                    );
                    let json = serde_json::to_string_pretty(&conn).unwrap_or_default();
                    dialog.copy.set_sensitive(!json.is_empty());
                    *dialog.report.borrow_mut() = json;
                    for (name, value) in conn.rows() {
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
                }
                None => {
                    dialog.report.borrow_mut().clear();
                    dialog.copy.set_sensitive(false);
                    let msg = if matches!(voice.state.phase, caper_client::state::Phase::Idle) {
                        "Join voice to see connection details."
                    } else {
                        "Waiting for connection statistics…"
                    };
                    dialog.body.append(&label(msg, &["muted"]));
                }
            }
            return;
        }
        let proc = voice.audio_processing_report();
        if let Some(proc) = proc {
            let text = serde_json::to_string_pretty(&serde_json::json!({
                "platform": std::env::consts::OS,
                "processing": proc,
            }))
            .unwrap_or_default();
            dialog.copy.set_sensitive(!text.is_empty());
            *dialog.report.borrow_mut() = text.clone();
            let view = label(&text, &["small", "monospace"]);
            view.set_selectable(true);
            view.set_wrap(true);
            dialog.body.append(&view);
        } else {
            dialog.copy.set_sensitive(false);
            dialog.report.borrow_mut().clear();
            dialog.body.append(&label(
                "No microphone capture started. Record a microphone check or join voice first.",
                &["muted"],
            ));
        }
    }
}
