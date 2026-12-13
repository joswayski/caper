//! The desktop's Audio test: microphone and speaker pickers with their
//! volumes, a speaker test, and a microphone test that compares the natural
//! and enhanced recording. Choices save to `audio-preferences-v1`. A child of
//! `app`.

use super::{App, clear};
use crate::ui::label;
use caper_client::voice::{MicrophoneState, VoiceOperation};
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The desktop's key for device choices and volumes.
pub(super) const PREFERENCES: &str = "audio-preferences-v1";
/// The input meter and recording timer redraw this often.
const METER: Duration = Duration::from_millis(80);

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
    meter: gtk::LevelBar,
    microphone_error: gtk::Label,
    samples: gtk::Box,
    shown_samples: RefCell<String>,
    /// Set while the dialog itself moves a control, so its handler skips.
    syncing: Rc<Cell<bool>>,
    /// 80 ms meter timer, armed only while a mic or speaker test is active.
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

    /// Your Input volume or Output volume, 0–200%, on the saved preferences
    /// the account bar's menus set: in Settings and your own call audio.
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

    pub(super) fn open_audio(self: &Rc<Self>) {
        if let Some(dialog) = self.audio.borrow().as_ref() {
            dialog.window.present();
            return;
        }
        self.voice.borrow_mut().refresh_devices();
        let window = gtk::Window::builder()
            .transient_for(&self.dialog_parent())
            .modal(true)
            .title("Audio test")
            .default_width(560)
            .default_height(780)
            .build();
        window.add_css_class("caper");
        window.add_css_class("dialog");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        root.add_css_class("dialog-body");
        root.append(&label("Audio test", &["dialog-title"]));
        root.append(&label(
            "Only you can hear audio tests.",
            &["muted", "small"],
        ));
        let syncing = Rc::new(Cell::new(false));

        let columns = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        columns.set_homogeneous(true);
        let mut pickers = Vec::new();
        let mut gains = Vec::new();
        let speaker_test = gtk::Button::with_label("Test speakers");
        let speaker_error = label(
            "Couldn’t play test audio. Check your output device and try again.",
            &["error", "small"],
        );
        speaker_error.set_wrap(true);
        for input in [true, false] {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
            let kind = if input { "Microphone" } else { "Speaker" };
            column.append(&label(kind, &["muted", "small", "strong"]));
            let list = crate::app::named::<gtk::DropDown>("GtkDropDown", kind);
            list.set_model(Some(&gtk::StringList::new(&[])));
            column.append(&list);
            let hint = label("", &["muted", "small"]);
            hint.set_wrap(true);
            column.append(&hint);
            let gain_title = if input {
                "Microphone volume"
            } else {
                "Speaker volume"
            };
            column.append(&label(gain_title, &["small", "strong"]));
            let gain = slider(0.0, 200.0);
            gain.set_value(f64::from(if input {
                self.voice.borrow().preferences.input_percent
            } else {
                self.voice.borrow().preferences.master_percent
            }));
            column.append(&gain);
            if !input {
                speaker_test.set_halign(gtk::Align::Start);
                column.append(&speaker_test);
                column.append(&speaker_error);
            }
            columns.append(&column);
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
            gain.connect_value_changed(move |scale| {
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
        root.append(&device_error);
        let refresh = gtk::Button::with_label("Refresh devices");
        refresh.set_halign(gtk::Align::Start);
        root.append(&refresh);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let title = label("Test your microphone", &["settings-section"]);
        title.set_hexpand(true);
        heading.append(&title);
        let elapsed = label("", &["strong"]);
        heading.append(&elapsed);
        root.append(&heading);
        root.append(&label(
            "Record a short clip to compare natural and enhanced audio.",
            &["muted"],
        ));
        let enhancement = gtk::Box::new(gtk::Orientation::Vertical, 6);
        enhancement.add_css_class("audio-panel");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = label("Voice enhancement", &["small", "strong"]);
        name.set_hexpand(true);
        top.append(&name);
        let strength_value = label("", &["small", "strong", "accent"]);
        top.append(&strength_value);
        enhancement.append(&top);
        let strength = slider(0.0, 100.0);
        strength.set_draw_value(false);
        strength.set_value(f64::from(
            self.voice.borrow().preferences.processing_strength,
        ));
        enhancement.append(&strength);
        let ends = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let natural = label("Natural", &["muted", "small"]);
        natural.set_hexpand(true);
        ends.append(&natural);
        ends.append(&label("Enhanced", &["muted", "small"]));
        enhancement.append(&ends);
        root.append(&enhancement);
        let test = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let microphone_button = gtk::Button::with_label("Test microphone");
        microphone_button.add_css_class("primary");
        microphone_button.set_size_request(160, 44);
        test.append(&microphone_button);
        let level = gtk::Box::new(gtk::Orientation::Vertical, 6);
        level.set_hexpand(true);
        level.set_valign(gtk::Align::Center);
        level.append(&label("Input level", &["muted", "small", "strong"]));
        let meter = gtk::LevelBar::for_interval(0.0, 1.0);
        meter.set_mode(gtk::LevelBarMode::Continuous);
        meter.add_css_class("input-meter");
        level.append(&meter);
        test.append(&level);
        root.append(&test);
        let microphone_error = label("", &["error", "small"]);
        microphone_error.set_wrap(true);
        root.append(&microphone_error);
        let samples = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        samples.set_homogeneous(true);
        root.append(&samples);
        // Debug accounts read the running test's audio diagnostics over it.
        let debug = self
            .state
            .borrow()
            .account
            .as_ref()
            .is_some_and(|account| account.debug_enabled);
        if debug {
            let diagnostics = gtk::Button::with_label("Audio diagnostics");
            diagnostics.set_halign(gtk::Align::Start);
            let weak = Rc::downgrade(self);
            diagnostics.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.open_report(false);
                }
            });
            root.append(&diagnostics);
        }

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
        microphone_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                {
                    let mut voice = app.voice.borrow_mut();
                    if matches!(voice.microphone, MicrophoneState::Recording(_)) {
                        voice.finish_mic_recording();
                    } else {
                        voice.start_mic_test();
                    }
                }
                app.render_audio();
            }
        });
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
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.close_audio();
                // Settings' volumes show what the test set.
                app.render_settings();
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
        let mut pickers = pickers.into_iter();
        let mut gains = gains.into_iter();
        let (Some(input), Some(output), Some(microphone_gain), Some(speaker_gain)) =
            (pickers.next(), pickers.next(), gains.next(), gains.next())
        else {
            return;
        };
        window.set_child(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&root)
                .build(),
        ));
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
            meter,
            microphone_error,
            samples,
            shown_samples: RefCell::default(),
            syncing,
            meter_timer: RefCell::default(),
        });
        self.render_audio();
        window.present();
    }

    /// Arms the 80 ms meter timer while a mic or speaker test is running;
    /// when both are idle the timer stops itself.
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
        let id = glib::timeout_add_local(METER, move || {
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

    /// Closing ends any test, as on the desktop.
    pub(super) fn close_audio(&self) {
        let Some(dialog) = self.audio.borrow_mut().take() else {
            return;
        };
        if let Some(id) = dialog.meter_timer.borrow_mut().take() {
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
        dialog.window.destroy();
    }

    pub(super) fn render_audio(self: &Rc<Self>) {
        let audio = self.audio.borrow();
        let Some(dialog) = audio.as_ref() else {
            return;
        };
        let choices = [self.device_choices(true), self.device_choices(false)];
        let mut voice = self.voice.borrow_mut();
        voice.sample_input_meter(Instant::now());
        let idle = matches!(voice.microphone, MicrophoneState::Idle);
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
            picker.list.set_sensitive(idle);
            picker
                .list
                .set_tooltip_text((!idle).then_some("End the microphone test to change devices."));
            // Only in place of an empty list: a refresh over listed devices
            // keeps the dialog still rather than pushing it down and back.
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
            "Test your microphone"
        });
        dialog
            .elapsed
            .set_label(&recording.map_or_else(String::new, |started| {
                format!("{:.1}s", started.elapsed().as_secs_f32().min(30.0))
            }));
        dialog.strength.set_sensitive(recording.is_none());
        let (text, busy) = match state {
            MicrophoneState::Recording(_) => ("Stop recording", false),
            MicrophoneState::Preparing | MicrophoneState::Processing(_) => ("Preparing…", true),
            _ => ("Test microphone", false),
        };
        dialog.microphone_button.set_label(text);
        dialog.microphone_button.set_sensitive(!busy);
        let level = voice.input_meter.iter().copied().fold(0.0_f32, f32::max);
        dialog.meter.set_value(if recording.is_some() {
            f64::from(level.clamp(0.0, 1.0))
        } else {
            0.0
        });
        let microphone_error = voice.microphone_error.clone().unwrap_or_default();
        dialog.microphone_error.set_label(&microphone_error);
        dialog
            .microphone_error
            .set_visible(!microphone_error.is_empty());
        drop(voice);
        self.ensure_audio_meter(dialog);

        let (recorded, playing, processing) = match state {
            MicrophoneState::Ready(recorded) => (Some(recorded), None, false),
            MicrophoneState::Playing { recorded, enhanced } => {
                (Some(recorded), Some(enhanced), false)
            }
            MicrophoneState::Processing(recorded) => (Some(recorded), None, true),
            _ => (None, None, false),
        };
        let key = format!("{recorded:?}|{playing:?}|{processing}");
        if *dialog.shown_samples.borrow() == key {
            return;
        }
        *dialog.shown_samples.borrow_mut() = key;
        clear(&dialog.samples);
        let Some(recorded) = recorded else {
            dialog.samples.set_visible(false);
            return;
        };
        dialog.samples.set_visible(true);
        for enhanced in [false, true] {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
            card.add_css_class("audio-panel");
            if enhanced && !processing {
                card.add_css_class("latest");
            }
            let name = if enhanced { "Enhanced" } else { "Natural" };
            card.append(&label(name, &["small", "strong"]));
            if enhanced && processing {
                card.append(&label("Preparing…", &["muted", "small"]));
                dialog.samples.append(&card);
                continue;
            }
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let this = playing == Some(enhanced);
            let play: gtk::Button = crate::app::named(
                "GtkButton",
                &format!("{} {name} audio sample", if this { "Stop" } else { "Play" }),
            );
            crate::app::show_text(&play, if this { "Stop" } else { "Play" });
            play.set_sensitive(!processing && (playing.is_none() || this));
            let weak = Rc::downgrade(self);
            play.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                {
                    let mut voice = app.voice.borrow_mut();
                    if this {
                        voice.stop_mic_playback();
                    } else {
                        voice.play_mic_sample(enhanced);
                    }
                }
                let weak = Rc::downgrade(&app);
                glib::idle_add_local_once(move || {
                    if let Some(app) = weak.upgrade() {
                        app.render_audio();
                    }
                });
            });
            line.append(&play);
            line.append(&label(
                &format!("{:.1}s", recorded.seconds),
                &["muted", "small"],
            ));
            card.append(&line);
            if recorded.silent {
                let silent = label(
                    "No audio detected. Check your microphone and try again.",
                    &["error", "small"],
                );
                silent.set_wrap(true);
                card.append(&silent);
            }
            dialog.samples.append(&card);
        }
    }
}

/// Connection details or Audio diagnostics: a report that refreshes each
/// second while it shows.
pub(super) struct ReportDialog {
    pub(super) window: gtk::Window,
    connection: bool,
    body: gtk::Box,
    status: gtk::Label,
    shown: RefCell<String>,
}

impl App {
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
        // Devices arrive from their lookup while the menu is open.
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
        if !matches!(voice.microphone, MicrophoneState::Idle) {
            body.append(&label(
                "End the microphone test to change devices.",
                &["small"],
            ));
            return;
        }
        body.append(&label(
            if input { "Microphone" } else { "Audio output" },
            &["muted", "small", "strong"],
        ));
        let devices = if input {
            voice.inputs.clone()
        } else {
            voice.outputs.clone()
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
        if refreshing && devices.is_empty() {
            body.append(&label("Finding devices…", &["muted", "small"]));
        } else if devices.is_empty() {
            let none = label(
                "No devices found. Check system audio settings.",
                &["muted", "small"],
            );
            none.set_wrap(true);
            body.append(&none);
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

    /// Connection details (during a call) or Audio diagnostics (debug
    /// accounts), as on the desktop.
    pub(super) fn open_report(self: &Rc<Self>, connection: bool) {
        if let Some(dialog) = self.report.borrow_mut().take() {
            if dialog.connection {
                self.voice.borrow().set_watching_diagnostics(false);
            }
            dialog.window.destroy();
        }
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
            .default_width(460)
            .default_height(if connection { 520 } else { 600 })
            .build();
        window.add_css_class("caper");
        window.add_css_class("dialog");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.add_css_class("dialog-body");
        root.append(&label(title, &["dialog-title"]));
        if !connection {
            let intro = label(
                "Local diagnostics only. No audio, device identifiers, or credentials. Nothing is uploaded.",
                &["muted", "small"],
            );
            intro.set_wrap(true);
            root.append(&intro);
        }
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.append(&body);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let copy_label = if connection {
            "Copy connection details"
        } else {
            "Copy diagnostics"
        };
        let copy: gtk::Button = crate::app::named("GtkButton", copy_label);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(
            &self
                .images
                .icon_image(crate::images::Icon::Copy, "#f3f4f5", 16),
        );
        line.append(&label(copy_label, &[]));
        copy.set_child(Some(&line));
        actions.append(&copy);
        let status = label("", &["muted", "small"]);
        actions.append(&status);
        root.append(&actions);
        let weak = Rc::downgrade(self);
        copy.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let copied = app.report_json(connection);
            let report = app.report.borrow();
            let Some(dialog) = report.as_ref() else {
                return;
            };
            match copied {
                Some(json) => {
                    dialog.window.clipboard().set_text(&json);
                    dialog.status.set_label(if connection {
                        "Copied connection details"
                    } else {
                        "Copied diagnostics"
                    });
                }
                None => dialog.status.set_label("Copy failed; try again."),
            }
        });
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                if connection {
                    app.voice.borrow().set_watching_diagnostics(false);
                }
                app.report.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        let keys = gtk::EventControllerKey::new();
        let handle = window.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape
                && let Some(window) = handle.upgrade()
            {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        window.set_child(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&root)
                .build(),
        ));
        *self.report.borrow_mut() = Some(ReportDialog {
            window: window.clone(),
            connection,
            body,
            status,
            shown: RefCell::default(),
        });
        self.render_report();
        window.present();
        let weak = Rc::downgrade(self);
        let own = window.downgrade();
        glib::timeout_add_local(Duration::from_secs(1), move || {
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
            app.receive_reports();
            app.render_report();
            glib::ControlFlow::Continue
        });
    }

    fn report_json(&self, connection: bool) -> Option<String> {
        let voice = self.voice.borrow();
        if connection {
            let (stats, _) = voice.diagnostics.as_ref()?;
            let report =
                caper_client::voice::ConnectionReport::new(voice.join_times.as_ref(), stats);
            serde_json::to_string_pretty(&report).ok()
        } else {
            serde_json::to_string_pretty(&serde_json::json!({
                "platform": std::env::consts::OS,
                "processing": voice.audio_processing_report(),
            }))
            .ok()
        }
    }

    fn render_report(&self) {
        let report = self.report.borrow();
        let Some(dialog) = report.as_ref() else {
            return;
        };
        let (rows, note) = if dialog.connection {
            let voice = self.voice.borrow();
            match &voice.diagnostics {
                Some((stats, _)) => (
                    caper_client::voice::ConnectionReport::new(voice.join_times.as_ref(), stats)
                        .rows()
                        .into_iter()
                        .map(|(label, value)| (label.to_owned(), value))
                        .collect(),
                    None,
                ),
                None => (
                    Vec::new(),
                    Some(
                        if matches!(voice.state.phase, caper_client::state::Phase::Idle) {
                            "Join voice to see connection details."
                        } else {
                            "Waiting for connection statistics…"
                        },
                    ),
                ),
            }
        } else {
            let missing = self.voice.borrow().audio_processing_report().is_none();
            (
                Vec::new(),
                missing
                    .then_some("No microphone capture started. Open Mic Test or join voice first."),
            )
        };
        let text = (!dialog.connection)
            .then(|| self.report_json(false))
            .flatten()
            .unwrap_or_default();
        let key = format!("{rows:?}|{note:?}|{text}");
        if *dialog.shown.borrow() == key {
            return;
        }
        *dialog.shown.borrow_mut() = key;
        clear(&dialog.body);
        if let Some(note) = note {
            let note = label(note, &["muted"]);
            note.set_wrap(true);
            dialog.body.append(&note);
        }
        if !rows.is_empty() {
            let grid = gtk::Grid::new();
            grid.set_column_spacing(28);
            grid.set_row_spacing(12);
            for (row, (name, value)) in rows.iter().enumerate() {
                grid.attach(&label(name, &["muted"]), 0, row as i32, 1, 1);
                grid.attach(&label(value, &[]), 1, row as i32, 1, 1);
            }
            dialog.body.append(&grid);
        }
        if !text.is_empty() {
            let json = label(&text, &["monospace", "small"]);
            json.set_selectable(true);
            json.set_wrap(true);
            dialog.body.append(&json);
        }
    }
}
