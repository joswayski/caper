//! Inline dictation and iMessage-style voice notes in the GTK4 composer.
//!
//! The microphone (`Dictate`) records inline inside the composer slot with
//! zero layout shift: a 60 fps Cairo Multi-strata Signal Drift waveform with a
//! per-session randomized prismatic palette, Stop (`■`, insert into draft), and
//! Send (`↑`, finish and send immediately). No timer, no live italic text stack,
//! and no 1-frame startup/transcribing flashes.
//!
//! Voice notes live under `+` → `Voice note`: a botanical-tinted inline pill
//! records with a live timer and Multi-strata waveform, then stops into an
//! inline playable preview with `+ Resume` (appending another take), Discard,
//! and `↑ Send`. A child of `app`.

use super::{App, State};
use crate::uploads::DraftFile;
use caper_client::uploads::{Body, Prepared};
use caper_client::voice_note::{
    self, LiveDictation, Recorder, RecorderEvent, StrataMeter, StrataSeed, StrataTheme,
};
use caper_client::worker::Command;
use gtk::{cairo, gdk, glib, prelude::*};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 60 fps frame interval while recording or playing a voice-note preview.
const FRAME: Duration = Duration::from_millis(16);
/// Anti-flash delay before showing "Starting microphone…".
const STARTING_HINT_DELAY: Duration = Duration::from_millis(350);
/// Anti-flash delay before showing "Transcribing…".
const FINISHING_HINT_DELAY: Duration = Duration::from_millis(250);

/// Recording mode inside the composer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Dictate,
    VoiceNote,
}

/// Where a recording was made: its conversation and composer.
#[derive(Clone)]
pub(super) struct Origin {
    channel: String,
    /// The thread's root for its composer; `None` for the conversation's.
    root: Option<String>,
}

pub(super) struct Recording {
    origin: Origin,
    mode: Mode,
    recorder: Recorder,
    prefix_duration: Duration,
    /// When the microphone opened; elapsed counts from here.
    started: Option<Instant>,
    /// When Stop / Send was pressed (or 10:00 hit).
    stopping_at: Option<Instant>,
    /// Dictation only: after transcription finishes, send immediately (`↑`).
    send_after: bool,
    meter: StrataMeter,
    /// Live dictation stream (kept warm silently for instant finish).
    live: Option<LiveDictation>,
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

/// A stopped voice note ready for inline playback, `+ Resume`, Discard, or `↑ Send`.
pub(super) struct VoicePreview {
    origin: Origin,
    prepared: Arc<Prepared>,
    samples: Vec<i16>,
    seed: StrataSeed,
}

/// A voice message sending on its own once uploaded, with the reply that
/// was above its composer.
pub(super) struct VoiceSend {
    pub(super) file: DraftFile,
    reply: Option<String>,
}

/// A finished dictation: transcribing, or failed with its audio kept.
pub(super) struct Dictation {
    key: u64,
    origin: Origin,
    prepared: Arc<Prepared>,
    error: Option<String>,
    send_after: bool,
    started_at: Instant,
    /// Live dictation's final words, for the first attempt only (Retry
    /// transcribes the recording).
    live: Option<LiveDictation>,
}

impl State {
    fn origin(&self, thread: bool) -> Option<Origin> {
        Some(Origin {
            channel: self.channel.clone()?,
            root: App::composer_root(self, thread),
        })
    }

    /// Whether `origin` is the composer on screen for `thread`.
    fn shows(&self, origin: &Origin, thread: bool) -> bool {
        self.channel.as_ref() == Some(&origin.channel)
            && App::composer_root(self, thread) == origin.root
            && (!thread || origin.root.is_some())
    }

    /// Why a recording can't be kept as a voice message here: one per
    /// message, within the attachment limit.
    fn voice_note_blocked(&self, origin: &Origin) -> Option<&'static str> {
        let mut staged = self
            .files
            .iter()
            .filter(|file| file.channel == origin.channel && file.thread_root_id == origin.root);
        let voice = staged.clone().any(|file| file.voice().is_some());
        (voice
            || staged
                .nth(caper_client::uploads::MAX_ATTACHMENTS - 1)
                .is_some())
        .then_some("Remove the voice message to record another")
    }
}

impl App {
    pub(super) fn connect_recording(self: &Rc<Self>) {
        // While recording or previewing, Escape discards and Enter finishes/sends.
        let keys = gtk::EventControllerKey::new();
        let app = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(app) = app.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let has_rec = app.recording.borrow().is_some();
            let has_prev = app.voice_preview.borrow().is_some();
            if (!has_rec && !has_prev) || !modifiers.is_empty() {
                return glib::Propagation::Proceed;
            }
            match key {
                gdk::Key::Escape => app.discard_recording(),
                gdk::Key::Return | gdk::Key::KP_Enter if has_rec => app.finish_recording(false),
                gdk::Key::Return | gdk::Key::KP_Enter if has_prev => app.send_voice_preview(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.ui.window.add_controller(keys);
        for thread in [false, true] {
            let composer = if thread {
                &self.ui.thread_composer
            } else {
                &self.ui.composer
            };
            let app = Rc::downgrade(self);
            composer.mic.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.start_recording(thread);
                }
            });
            let bar = &composer.recording;
            let app = Rc::downgrade(self);
            bar.play.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.toggle_voice_preview_play();
                }
            });
            let app = Rc::downgrade(self);
            bar.resume.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.resume_voice_note();
                }
            });
            let app = Rc::downgrade(self);
            bar.discard.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.discard_recording();
                }
            });
            let app = Rc::downgrade(self);
            bar.stop.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.finish_recording(false);
                }
            });
            let app = Rc::downgrade(self);
            bar.send.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    if app.voice_preview.borrow().is_some() {
                        app.send_voice_preview();
                    } else {
                        app.finish_recording(true);
                    }
                }
            });
            // Click-to-seek on the preview waveform
            let click = gtk::GestureClick::new();
            let app = Rc::downgrade(self);
            let meter_weak = bar.meter.downgrade();
            click.connect_released(move |_, _, x, _| {
                if let (Some(app), Some(meter)) = (app.upgrade(), meter_weak.upgrade()) {
                    let w = f64::from(meter.width()).max(1.0);
                    let frac = (x / w).clamp(0.0, 1.0);
                    app.seek_voice_preview(frac);
                }
            });
            bar.meter.add_controller(click);

            let app = Rc::downgrade(self);
            bar.meter.set_draw_func(move |_, cr, width, height| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                if let Ok(recording) = app.recording.try_borrow()
                    && let Some(recording) = recording.as_ref()
                {
                    let reduced = !gtk::Settings::default()
                        .is_none_or(|settings| settings.is_gtk_enable_animations());
                    let (frac, t) = recording.meter.phase(Instant::now(), reduced);
                    draw_strata_cairo(cr, width, height, &recording.meter, frac, t);
                    return;
                }
                if let Ok(preview) = app.voice_preview.try_borrow()
                    && let Some(preview) = preview.as_ref()
                {
                    let (playing, pos) = app.images.voice.staged_state(&preview.prepared);
                    let dur = preview.prepared.duration_ms.unwrap_or(0);
                    let progress = if dur > 0 {
                        (pos.unwrap_or(0) as f32 / dur as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let peaks = preview
                        .prepared
                        .voice
                        .as_ref()
                        .and_then(|v| v.waveform.as_deref())
                        .and_then(voice_note::decode_base64)
                        .unwrap_or_default();
                    draw_preview_cairo(cr, width, height, &peaks, progress, &preview.seed, playing);
                }
            });
            let row = &composer.dictation;
            let app = Rc::downgrade(self);
            row.retry.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.send_dictation();
                }
            });
            let app = Rc::downgrade(self);
            row.keep.connect_clicked(move |_| {
                if let Some(app) = app.upgrade()
                    && let Some(dictation) = app.dictation.take()
                {
                    app.keep_voice(dictation.origin, dictation.prepared, false);
                }
            });
            let app = Rc::downgrade(self);
            row.drop.connect_clicked(move |_| {
                if let Some(app) = app.upgrade() {
                    app.dictation.take();
                    app.render();
                }
            });
        }
    }

    /// Whether a composer's microphone records, and why not.
    fn mic_state(&self, state: &State, _thread: bool) -> (bool, &'static str) {
        if !Self::can_attach(state) {
            (false, "File uploads are unavailable")
        } else if self.recording.borrow().is_some() || self.voice_preview.borrow().is_some() {
            (false, "Finish the current recording first")
        } else if self.dictation.borrow().is_some() {
            (false, "Finish the current dictation first")
        } else if self.gif_picker.borrow().is_some() {
            (false, "Close the GIF picker first")
        } else {
            (true, "")
        }
    }

    /// Starts inline dictation from the composer's microphone button.
    fn start_recording(self: &Rc<Self>, thread: bool) {
        self.begin_recording(thread, Mode::Dictate, Vec::new(), Duration::ZERO);
    }

    /// Starts an iMessage-style voice note from `+` → `Voice note`.
    pub(super) fn start_voice_note(self: &Rc<Self>, thread: bool) {
        self.begin_recording(thread, Mode::VoiceNote, Vec::new(), Duration::ZERO);
    }

    /// Resumes recording onto an existing stopped voice-note preview (`+ Resume`).
    fn resume_voice_note(self: &Rc<Self>) {
        let Some(prev) = self.voice_preview.take() else {
            return;
        };
        self.images.voice.stop();
        let thread = prev.origin.root.is_some();
        let prefix_dur = Duration::from_millis(prev.prepared.duration_ms.unwrap_or(0));
        self.begin_recording(thread, Mode::VoiceNote, prev.samples, prefix_dur);
    }

    fn begin_recording(
        self: &Rc<Self>,
        thread: bool,
        mode: Mode,
        prefix: Vec<i16>,
        prefix_duration: Duration,
    ) {
        let (origin, token) = {
            let mut state = self.state.borrow_mut();
            if !self.mic_state(&state, thread).0 {
                return;
            }
            if mode == Mode::VoiceNote
                && let Some(o) = state.origin(thread)
                && state.voice_note_blocked(&o).is_some()
            {
                return;
            }
            state.send_error = None;
            (state.origin(thread), state.token.clone())
        };
        let Some(origin) = origin else {
            return;
        };
        self.images.voice.stop();
        let (input, gain, strength) = {
            let voice = self.voice.borrow();
            (
                voice.preferences.input.clone(),
                voice.preferences.input_percent,
                voice.preferences.processing_strength,
            )
        };
        let live = if mode == Mode::Dictate {
            token.map(|token| LiveDictation::start(self.api.base(), token, || {}))
        } else {
            None
        };
        let recorder =
            Recorder::start_with_prefix(prefix, input, gain, strength, live.as_ref(), || {});
        let theme = StrataTheme::Prismatic;
        self.recording.replace(Some(Recording {
            origin,
            mode,
            recorder,
            prefix_duration,
            started: None,
            stopping_at: None,
            send_after: false,
            meter: StrataMeter::new(theme),
            live,
            opened: Instant::now(),
        }));
        self.tick_recording();
        self.render();
    }

    /// Discards active dictation, voice-note recording, or voice-note preview.
    fn discard_recording(self: &Rc<Self>) {
        let dropped_rec = self.recording.take().is_some();
        let dropped_prev = self.voice_preview.take().is_some();
        if dropped_prev {
            self.images.voice.stop();
        }
        if dropped_rec || dropped_prev {
            self.render();
        }
    }

    fn toggle_voice_preview_play(self: &Rc<Self>) {
        let prepared = self
            .voice_preview
            .borrow()
            .as_ref()
            .map(|p| p.prepared.clone());
        if let Some(prepared) = prepared {
            self.images
                .voice
                .play(&crate::playback::Source::Staged(&prepared), None);
            self.tick_recording();
            self.render_recording();
        }
    }

    fn seek_voice_preview(self: &Rc<Self>, frac: f64) {
        let prepared = self
            .voice_preview
            .borrow()
            .as_ref()
            .map(|p| p.prepared.clone());
        if let Some(prepared) = prepared {
            let dur = prepared.duration_ms.unwrap_or(0);
            let at = ((dur as f64) * frac).round() as u64;
            self.images
                .voice
                .play(&crate::playback::Source::Staged(&prepared), Some(at));
            self.tick_recording();
            self.render_recording();
        }
    }

    fn send_voice_preview(self: &Rc<Self>) {
        let Some(prev) = self.voice_preview.take() else {
            return;
        };
        self.images.voice.stop();
        self.keep_voice(prev.origin, prev.prepared, true);
    }

    /// Stops recording: `send_after = false` (`■`) inserts dictated text or opens voice-note preview;
    /// `send_after = true` (`↑`) finishes and sends immediately.
    fn finish_recording(self: &Rc<Self>, send_after: bool) {
        if let Some(recording) = self.recording.borrow_mut().as_mut()
            && recording.started.is_some()
            && !recording.sending()
        {
            recording.stopping_at = Some(Instant::now());
            recording.send_after = send_after;
            recording.recorder.finish();
            if let Some(live) = &recording.live {
                live.finish();
            }
        }
        self.render();
    }

    /// 60 fps tick for live Multi-strata recording, delayed dictation spinner,
    /// and voice-note preview playback progress.
    fn tick_recording(self: &Rc<Self>) {
        if self.recording_ticking.replace(true) {
            return;
        }
        let app = Rc::downgrade(self);
        glib::timeout_add_local(FRAME, move || {
            let Some(app) = app.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let active_rec = app.recording.borrow().is_some();
            let active_dict = app.dictation.borrow().as_ref().is_some_and(|d| {
                d.error.is_none() && d.started_at.elapsed() < FINISHING_HINT_DELAY
            });
            let active_prev_play = app
                .voice_preview
                .borrow()
                .as_ref()
                .is_some_and(|p| app.images.voice.staged_state(&p.prepared).0);
            if !active_rec && !active_dict && !active_prev_play {
                // One final pass lets dictation flip to the spinner if its
                // delay just elapsed before parking the 60 Hz timer.
                app.render_recording();
                app.recording_ticking.set(false);
                return glib::ControlFlow::Break;
            }
            loop {
                let event = app
                    .recording
                    .borrow()
                    .as_ref()
                    .and_then(|recording| recording.recorder.poll());
                let Some(event) = event else {
                    break;
                };
                app.recorder_event(event);
            }
            let now = Instant::now();
            if let Some(recording) = app.recording.borrow_mut().as_mut()
                && recording.started.is_some()
                && !recording.sending()
            {
                let level = voice_note::perceptual(recording.recorder.level());
                recording.meter.sample(level);
                let reduced = !gtk::Settings::default()
                    .is_none_or(|settings| settings.is_gtk_enable_animations());
                recording.meter.step(now, reduced);
                if recording.elapsed() >= voice_note::MAX_DURATION {
                    recording.stopping_at = Some(now);
                }
            }
            app.render_recording();
            glib::ControlFlow::Continue
        });
    }

    fn recorder_event(self: &Rc<Self>, event: RecorderEvent) {
        match event {
            RecorderEvent::Started => {
                let thread = match self.recording.borrow_mut().as_mut() {
                    Some(recording) => {
                        recording.started = Some(Instant::now());
                        recording.origin.root.is_some()
                    }
                    None => return,
                };
                self.render_recording();
                let composer = if thread {
                    &self.ui.thread_composer
                } else {
                    &self.ui.composer
                };
                composer.recording.stop.grab_focus();
            }
            RecorderEvent::TooShort => {
                self.recording.take();
            }
            RecorderEvent::Failed(error) => {
                self.recording.take();
                self.state.borrow_mut().send_error = Some(error);
            }
            RecorderEvent::Ready(prepared) => {
                let Some(recording) = self.recording.take() else {
                    return;
                };
                let lost = recording.recorder.input_lost();
                let samples = recording.recorder.take_samples();
                let prepared = Arc::new(*prepared);
                match recording.mode {
                    Mode::VoiceNote => {
                        if recording.send_after {
                            self.keep_voice(recording.origin, prepared, true);
                        } else {
                            self.voice_preview.replace(Some(VoicePreview {
                                origin: recording.origin,
                                prepared,
                                samples,
                                seed: recording.meter.seed,
                            }));
                        }
                    }
                    Mode::Dictate => {
                        self.dictation.replace(Some(Dictation {
                            key: 0,
                            origin: recording.origin,
                            prepared,
                            error: None,
                            send_after: recording.send_after,
                            started_at: Instant::now(),
                            live: recording.live,
                        }));
                        self.send_dictation();
                        self.tick_recording();
                    }
                }
                if lost {
                    self.state.borrow_mut().send_error = Some(voice_note::INPUT_LOST.into());
                }
            }
        }
        self.render();
    }

    /// Transcribes the dictation (again, for Retry).
    fn send_dictation(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            let mut dictation = self.dictation.borrow_mut();
            let Some(dictation) = dictation.as_mut() else {
                return;
            };
            let Body::Memory(audio) = &dictation.prepared.body else {
                dictation.error = Some(voice_note::dictation_error(Some(400)).into());
                return;
            };
            let Some(token) = state.token.clone() else {
                dictation.error = Some(voice_note::dictation_error(Some(401)).into());
                return;
            };
            dictation.error = None;
            dictation.started_at = Instant::now();
            state.file_keys += 1;
            dictation.key = state.file_keys;
            self.worker.send(Command::Dictate {
                token,
                key: dictation.key,
                audio: audio.clone(),
                content_type: dictation.prepared.content_type.clone(),
                live: dictation.live.take(),
            });
        }
        self.render();
    }

    /// The server's answer: inserts words into the composer (and sends immediately
    /// if the user clicked `↑`).
    pub(super) fn dictated(self: &Rc<Self>, key: u64, result: Result<String, Option<u16>>) {
        let (origin, send_after) = match self.dictation.borrow().as_ref() {
            Some(dictation) if dictation.key == key => {
                (dictation.origin.clone(), dictation.send_after)
            }
            _ => return,
        };
        let thread = origin.root.is_some();
        let here = self.state.borrow().shows(&origin, thread);
        let failure = match result {
            Err(status) => Some(voice_note::dictation_error(status).to_owned()),
            Ok(words) if words.trim().is_empty() => {
                self.dictation.take();
                let composer = if thread {
                    &self.ui.thread_composer
                } else {
                    &self.ui.composer
                };
                let face = composer.mic_face.clone();
                face.add_css_class("nudge");
                glib::timeout_add_local_once(Duration::from_millis(260), move || {
                    face.remove_css_class("nudge");
                });
                self.render();
                return;
            }
            Ok(_) if !here => Some("Open the conversation again to insert them.".to_owned()),
            Ok(words) => (!self.insert_dictation(thread, &words))
                .then(|| "Messages can be at most 4,000 characters.".to_owned()),
        };
        match failure {
            Some(error) => {
                if let Some(dictation) = self.dictation.borrow_mut().as_mut() {
                    dictation.error = Some(error);
                }
                self.render();
            }
            None => {
                self.dictation.take();
                self.render();
                let editing = !thread
                    && matches!(
                        self.state.borrow().compose,
                        Some(super::Compose::Edit { .. })
                    );
                if send_after && !editing {
                    self.send_message(thread);
                }
            }
        }
    }

    /// Inserts dictated words over the composer's selection, spaced from
    /// the words around them. False when the draft would be too long.
    fn insert_dictation(&self, thread: bool, words: &str) -> bool {
        let composer = if thread {
            &self.ui.thread_composer
        } else {
            &self.ui.composer
        };
        let buffer = composer.view.buffer();
        let text = composer.text();
        let (start, end) = buffer.selection_bounds().map_or_else(
            || {
                let caret = buffer.iter_at_mark(&buffer.get_insert()).offset();
                (caret, caret)
            },
            |(start, end)| (start.offset(), end.offset()),
        );
        let (start, end) = (start.max(0) as usize, end.max(0) as usize);
        let before: String = text.chars().take(start).collect();
        let after: String = text.chars().skip(end).collect();
        let spaced = voice_note::dictation_text(&before, &after, words);
        let token = caper_client::emoji::Token {
            start,
            end,
            query: String::new(),
        };
        let Some((value, caret)) = caper_client::emoji::insert(&text, &token, &spaced) else {
            return false;
        };
        buffer.set_text(&value);
        buffer.place_cursor(&buffer.iter_at_offset(caret as i32));
        composer.view.grab_focus();
        true
    }

    /// Uploads a voice note; when `send_now` is true (preview `↑ Send`) or the
    /// legacy `voice-send-on-stop-v1` pref is enabled, sends it directly.
    fn keep_voice(self: &Rc<Self>, origin: Origin, prepared: Arc<Prepared>, send_now: bool) {
        let send_immediately = send_now || self.voice_send_on_stop();
        {
            let mut state = self.state.borrow_mut();
            let (Some(token), Some(settings)) = (state.token.clone(), state.uploads.clone()) else {
                return;
            };
            state.file_keys += 1;
            let thread = origin.root.is_some();
            let mut file =
                DraftFile::recorded(state.file_keys, origin.channel, origin.root, prepared);
            if file.upload.restart().is_some() {
                self.worker.send(file.command(token, settings));
            }
            let editing = !thread && matches!(state.compose, Some(super::Compose::Edit { .. }));
            if send_immediately && !editing {
                let reply = match (&state.compose, thread) {
                    (Some(super::Compose::Reply { id, .. }), false) => Some(id.clone()),
                    _ => None,
                };
                if reply.is_some() {
                    state.compose = None;
                }
                state.voice_sends.push(VoiceSend { file, reply });
            } else {
                state.files.push(file);
            }
            state.files_revision += 1;
        }
        self.render();
    }

    /// "Send voice messages as soon as I stop recording", per device.
    pub(super) fn voice_send_on_stop(&self) -> bool {
        self.prefs
            .get::<bool>("voice-send-on-stop-v1")
            .unwrap_or(false)
    }

    pub(super) fn set_voice_send_on_stop(&self, enabled: bool) {
        self.prefs.set("voice-send-on-stop-v1", enabled);
    }

    /// Sends the oldest uploaded voice message once the conversation has no
    /// other send in flight: on its own, so the composer's text and files
    /// stay where they are.
    pub(super) fn send_voice_messages(&self, state: &mut State) {
        if state.pending.is_some() {
            return;
        }
        let (Some(chat_token), Some(channel)) = (
            state.session.as_ref().map(|session| session.token.clone()),
            state.channel.clone(),
        ) else {
            return;
        };
        let Some(index) = state.voice_sends.iter().position(|send| {
            send.file.channel == channel
                && send.file.attachment.is_some()
                && send.file.error.is_none()
        }) else {
            return;
        };
        let send = state.voice_sends.remove(index);
        let Some(id) = send.file.attachment.as_ref().map(|file| file.id.clone()) else {
            return;
        };
        let outgoing = caper_client::worker::Outgoing {
            thread_root_id: send.file.thread_root_id.clone(),
            reply_to_id: send.reply,
            attachment_ids: vec![id],
            ..caper_client::worker::Outgoing::new(channel, String::new())
        };
        self.worker
            .send(outgoing.command(state.generation, state.token.clone(), chat_token));
        state.pending = Some(super::Pending {
            client_id: outgoing.client_id.clone(),
            thread: outgoing.thread_root_id.clone(),
            outgoing,
            unconfirmed: false,
            retry_attempts: 0,
            retry_scheduled: false,
            text: String::new(),
            created_at: chrono::Local::now().to_rfc3339(),
            reply_quote: None,
            files: vec![send.file],
            gif: None,
            share: None,
        });
        state.files_revision += 1;
    }

    /// Drops voice messages sending outside `channel`, the conversation
    /// being opened.
    pub(super) fn discard_voice_sends(&self, state: &mut State, channel: Option<&str>) {
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut state.voice_sends)
            .into_iter()
            .partition(|send| Some(send.file.channel.as_str()) == channel);
        state.voice_sends = kept;
        self.cancel_voice_sends(state, gone);
    }

    /// Stops their uploads and gives back what was reserved.
    fn cancel_voice_sends(&self, state: &State, sends: Vec<VoiceSend>) {
        let ids: Vec<String> = sends
            .iter()
            .inspect(|send| send.file.stop())
            .filter_map(|send| send.file.attachment.as_ref().map(|file| file.id.clone()))
            .collect();
        if let Some(token) = state.token.clone()
            && !ids.is_empty()
        {
            self.worker.send(Command::CancelAssets { token, ids });
        }
    }

    /// Retry (`retry`), or Cancel and Discard, for a voice message's send.
    fn voice_send_action(self: &Rc<Self>, key: u64, retry: bool) {
        {
            let mut state = self.state.borrow_mut();
            let Some(index) = state
                .voice_sends
                .iter()
                .position(|send| send.file.key == key)
            else {
                return;
            };
            if retry {
                let (Some(token), Some(settings)) = (state.token.clone(), state.uploads.clone())
                else {
                    return;
                };
                let file = &mut state.voice_sends[index].file;
                if file.upload.restart().is_some() {
                    self.worker.send(file.command(token, settings));
                }
            } else {
                let send = state.voice_sends.remove(index);
                self.cancel_voice_sends(&state, vec![send]);
            }
            state.files_revision += 1;
        }
        self.render();
    }

    /// Signing out drops what was recording, previewing, or transcribing.
    pub(super) fn clear_recording(&self) {
        self.recording.take();
        self.dictation.take();
        if self.voice_preview.take().is_some() {
            self.images.voice.stop();
        }
    }

    /// Each composer's microphone, inline dictation / voice-note pill, and dictation row.
    pub(super) fn render_recording(self: &Rc<Self>) {
        let Ok(state) = self.state.try_borrow() else {
            return;
        };
        let recording = self.recording.borrow();
        let dictation = self.dictation.borrow();
        let preview = self.voice_preview.borrow();
        let send_on_stop = self.voice_send_on_stop();
        for thread in [false, true] {
            let composer = if thread {
                &self.ui.thread_composer
            } else {
                &self.ui.composer
            };
            let (enabled, why) = self.mic_state(&state, thread);
            composer.mic.set_sensitive(enabled);
            composer
                .mic
                .set_tooltip_text(Some(if enabled { "Dictate" } else { why }));

            let rec_here = recording
                .as_ref()
                .filter(|recording| state.shows(&recording.origin, thread));
            let prev_here = preview
                .as_ref()
                .filter(|preview| state.shows(&preview.origin, thread));
            let active_bar = rec_here.is_some() || prev_here.is_some();

            composer.line.set_visible(!active_bar);
            let bar = &composer.recording;
            bar.root.set_visible(active_bar);

            if let Some(recording) = rec_here {
                let is_voice = recording.mode == Mode::VoiceNote;
                if is_voice {
                    bar.root.add_css_class("voice-note-pill");
                } else {
                    bar.root.remove_css_class("voice-note-pill");
                }
                let started = recording.started.is_some();
                let live = started && !recording.sending();

                bar.play.set_visible(false);
                bar.resume.set_visible(false);
                bar.draft_preview.set_visible(false);
                bar.timer.set_visible(false);

                // Anti-flash delayed hints (350 ms startup / 250 ms finishing).
                let note = if let Some(at) = recording.stopping_at {
                    if at.elapsed() >= FINISHING_HINT_DELAY {
                        if is_voice {
                            "Preparing voice note…"
                        } else {
                            "Transcribing…"
                        }
                    } else {
                        ""
                    }
                } else if !started && recording.opened.elapsed() >= STARTING_HINT_DELAY {
                    "Starting microphone…"
                } else {
                    ""
                };
                bar.note.set_label(note);
                bar.note.set_visible(!note.is_empty());
                bar.meter.set_visible(note.is_empty());
                bar.meter.queue_draw();

                let set_tip = |widget: &gtk::Button, tip: &str| {
                    if widget.tooltip_text().as_deref() != Some(tip) {
                        widget.set_tooltip_text(Some(tip));
                    }
                };
                bar.discard.set_visible(true);
                set_tip(
                    &bar.discard,
                    if is_voice {
                        "Discard voice note"
                    } else {
                        "Cancel dictation"
                    },
                );
                bar.stop.set_visible(true);
                bar.stop.set_sensitive(live);
                set_tip(
                    &bar.stop,
                    if is_voice {
                        "Stop to preview voice note"
                    } else {
                        "Stop and insert into draft"
                    },
                );
                bar.send.set_visible(true);
                bar.send.set_sensitive(live);
                set_tip(
                    &bar.send,
                    if is_voice {
                        "Send voice note"
                    } else {
                        "Finish and send"
                    },
                );
            } else if let Some(preview) = prev_here {
                let set_tip = |widget: &gtk::Button, tip: &str| {
                    if widget.tooltip_text().as_deref() != Some(tip) {
                        widget.set_tooltip_text(Some(tip));
                    }
                };
                bar.root.add_css_class("voice-note-pill");
                let (playing, _) = self.images.voice.staged_state(&preview.prepared);
                bar.play.set_visible(true);
                bar.play_face
                    .set_visible_child_name(if playing { "pause" } else { "play" });
                set_tip(
                    &bar.play,
                    if playing {
                        "Pause voice note"
                    } else {
                        "Play voice note"
                    },
                );
                bar.draft_preview.set_visible(false);
                bar.note.set_visible(false);
                bar.meter.set_visible(true);
                bar.meter.queue_draw();

                bar.timer.set_visible(false);
                bar.resume.set_visible(false);
                bar.discard.set_visible(true);
                set_tip(&bar.discard, "Discard voice note");
                bar.stop.set_visible(false);
                bar.send.set_visible(true);
                bar.send.set_sensitive(true);
                set_tip(&bar.send, "Send voice note");
            }

            let row = &composer.dictation;
            let shown = dictation
                .as_ref()
                .filter(|dictation| state.shows(&dictation.origin, thread));
            // Delay the in-place finishing spinner by 250 ms so fast live dictations never flash.
            let busy = shown.is_some_and(|dictation| {
                dictation.error.is_none() && dictation.started_at.elapsed() >= FINISHING_HINT_DELAY
            });
            composer
                .mic_face
                .set_visible_child_name(if busy { "busy" } else { "mic" });
            composer.mic_busy.set_spinning(busy);
            if busy && composer.mic.tooltip_text().as_deref() != Some("Transcribing…") {
                composer.mic.set_tooltip_text(Some("Transcribing…"));
            }
            let failed = shown
                .and_then(|dictation| dictation.error.as_ref().map(|error| (dictation, error)));
            row.root.set_visible(failed.is_some());
            if let Some((dictation, error)) = failed {
                row.text
                    .set_label(&format!("Couldn’t insert your words. {error}"));
                row.keep
                    .set_visible(state.voice_note_blocked(&dictation.origin).is_none());
                row.keep.set_label(if send_on_stop {
                    "Send as voice note"
                } else {
                    "Keep as voice note"
                });
            }
            self.render_voice_sends(&state, thread);
        }
    }
}

impl App {
    /// A composer's voice messages still uploading or failed, above it.
    fn render_voice_sends(self: &Rc<Self>, state: &State, thread: bool) {
        let root = Self::composer_root(state, thread);
        let rows: Vec<_> = state
            .voice_sends
            .iter()
            .filter(|send| {
                state.channel.as_ref() == Some(&send.file.channel)
                    && send.file.thread_root_id == root
                    && thread == root.is_some()
                    && (send.file.attachment.is_none() || send.file.error.is_some())
            })
            .map(|send| {
                (
                    send.file.key,
                    (send.file.progress.clamp(0.0, 1.0) * 100.0).round() as u32,
                    send.file.error.clone(),
                )
            })
            .collect();
        let shown = format!("{rows:?}");
        if self.voice_send_rows.borrow()[usize::from(thread)] == shown {
            return;
        }
        self.voice_send_rows.borrow_mut()[usize::from(thread)] = shown;
        let sends = if thread {
            &self.ui.thread_composer.sends
        } else {
            &self.ui.composer.sends
        };
        while let Some(child) = sends.first_child() {
            sends.remove(&child);
        }
        sends.set_visible(!rows.is_empty());
        for (key, percent, error) in rows {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.add_css_class("dictation-row");
            let color = if error.is_some() {
                "#ff9b82"
            } else {
                "#b9bcbe"
            };
            let icon = self.images.icon_image(crate::images::Icon::Mic, color, 16);
            icon.set_valign(gtk::Align::Center);
            row.append(&icon);
            let text = gtk::Label::new(Some(&match &error {
                Some(error) => format!("Voice message not sent. {error}"),
                None => format!("Sending voice message… {percent}%"),
            }));
            text.add_css_class("small");
            text.add_css_class(if error.is_some() { "error" } else { "muted" });
            text.set_wrap(true);
            text.set_xalign(0.0);
            row.append(&text);
            let buttons: &[(&str, bool)] = if error.is_some() {
                &[("Retry", true), ("Discard", false)]
            } else {
                &[("Cancel", false)]
            };
            for &(name, retry) in buttons {
                let button = gtk::Button::with_label(name);
                button.add_css_class("small-button");
                button.set_valign(gtk::Align::Center);
                let app = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(app) = app.upgrade() {
                        app.voice_send_action(key, retry);
                    }
                });
                row.append(&button);
            }
            sends.append(&row);
        }
    }
}

fn rgb_f64(hex: u32) -> (f64, f64, f64) {
    (
        f64::from((hex >> 16) & 0xFF) / 255.0,
        f64::from((hex >> 8) & 0xFF) / 255.0,
        f64::from(hex & 0xFF) / 255.0,
    )
}

/// Draws the 4-layer Multi-strata Signal Drift waveform using Cairo with a
/// horizontal linear gradient across the session's randomized palette and a
/// wide smooth left fade.
pub(crate) fn draw_strata_cairo(
    cr: &cairo::Context,
    width: i32,
    height: i32,
    meter: &StrataMeter,
    frac: f32,
    t: f32,
) {
    let (w, h) = (f64::from(width), f64::from(height));
    if w <= 4.0 || h <= 4.0 {
        return;
    }
    let mid_y = h / 2.0;
    let pts = ((w / 4.5).round() as usize).clamp(32, 96);
    let dx = w / (pts - 1) as f64;
    let colors = meter.seed.colors;

    let make_grad = |opacity: f64| -> cairo::LinearGradient {
        let g = cairo::LinearGradient::new(0.0, mid_y, w, mid_y);
        let (r0, g0, b0) = rgb_f64(colors[0]);
        let (r1, g1, b1) = rgb_f64(colors[1]);
        let (r2, g2, b2) = rgb_f64(colors[2]);
        let (r3, g3, b3) = rgb_f64(colors[3]);
        let (r4, g4, b4) = rgb_f64(colors[4]);
        g.add_color_stop_rgba(0.0, r0, g0, b0, 0.0);
        g.add_color_stop_rgba(0.24, r0, g0, b0, opacity * 0.55);
        g.add_color_stop_rgba(0.48, r1, g1, b1, opacity);
        g.add_color_stop_rgba(0.72, r2, g2, b2, opacity);
        g.add_color_stop_rgba(0.88, r3, g3, b3, opacity);
        g.add_color_stop_rgba(1.0, r4, g4, b4, opacity * 0.92);
        g
    };

    // Faint horizon line
    let horizon = make_grad(0.18);
    let _ = cr.set_source(&horizon);
    cr.set_line_width(1.0);
    cr.move_to(0.0, mid_y);
    cr.line_to(w, mid_y);
    let _ = cr.stroke();

    // 4 nested strata from outermost (3) to innermost (0)
    let fill_alphas = [0.68_f64, 0.42, 0.24, 0.13];
    let edge_alphas = [0.78_f64, 0.50, 0.30, 0.16];
    for k in (0..4).rev() {
        let profile = meter.profile(k, pts, h as f32, frac, t);
        let fill = make_grad(fill_alphas[k]);
        let _ = cr.set_source(&fill);
        cr.new_path();
        cr.move_to(0.0, mid_y - f64::from(profile[0]));
        for (i, amp) in profile.iter().enumerate().skip(1) {
            cr.line_to(i as f64 * dx, mid_y - f64::from(*amp));
        }
        for (i, amp) in profile.iter().enumerate().rev() {
            cr.line_to(i as f64 * dx, mid_y + f64::from(*amp));
        }
        cr.close_path();
        let _ = cr.fill();

        let edge = make_grad(edge_alphas[k]);
        let _ = cr.set_source(&edge);
        cr.set_line_width(if k == 0 { 1.35 } else { 0.9 });
        for sign in [-1.0_f64, 1.0_f64] {
            cr.new_path();
            cr.move_to(0.0, mid_y + sign * f64::from(profile[0]));
            for (i, amp) in profile.iter().enumerate().skip(1) {
                cr.line_to(i as f64 * dx, mid_y + sign * f64::from(*amp));
            }
            let _ = cr.stroke();
        }
    }
}

/// Draws a static scrubbable Multi-strata prismatic waveform for a voice note.
pub(crate) fn draw_preview_cairo(
    cr: &cairo::Context,
    width: i32,
    height: i32,
    peaks: &[u8],
    progress: f32,
    seed: &StrataSeed,
    show_playhead: bool,
) {
    let (w, h) = (f64::from(width), f64::from(height));
    if w <= 4.0 || h <= 4.0 {
        return;
    }
    let mid_y = h / 2.0;
    let pts = ((w / 4.5).round() as usize).clamp(32, 96);
    let dx = w / (pts - 1) as f64;
    let colors = seed.colors;
    let clamped = f64::from(progress.clamp(0.0, 1.0));

    let make_grad = |opacity: f64| -> cairo::LinearGradient {
        let g = cairo::LinearGradient::new(0.0, mid_y, w, mid_y);
        let (r0, g0, b0) = rgb_f64(colors[0]);
        let (r1, g1, b1) = rgb_f64(colors[1]);
        let (r2, g2, b2) = rgb_f64(colors[2]);
        let (r3, g3, b3) = rgb_f64(colors[3]);
        let (r4, g4, b4) = rgb_f64(colors[4]);
        g.add_color_stop_rgba(0.0, r0, g0, b0, opacity * 0.72);
        g.add_color_stop_rgba(0.25, r1, g1, b1, opacity);
        g.add_color_stop_rgba(0.55, r2, g2, b2, opacity);
        g.add_color_stop_rgba(0.82, r3, g3, b3, opacity);
        g.add_color_stop_rgba(1.0, r4, g4, b4, opacity * 0.8);
        g
    };

    let profiles: [Vec<f32>; 4] = [
        StrataMeter::preview_profile(seed, peaks, 3, pts, h as f32),
        StrataMeter::preview_profile(seed, peaks, 2, pts, h as f32),
        StrataMeter::preview_profile(seed, peaks, 1, pts, h as f32),
        StrataMeter::preview_profile(seed, peaks, 0, pts, h as f32),
    ];

    let paint_strata = |intensity: f64| {
        for (idx, alpha) in [(0usize, 0.17 * intensity), (1usize, 0.22 * intensity)] {
            let prof = &profiles[idx];
            let fill = make_grad(alpha);
            let _ = cr.set_source(&fill);
            cr.new_path();
            cr.move_to(0.0, mid_y - f64::from(prof[0]));
            for (i, amp) in prof.iter().enumerate().skip(1) {
                cr.line_to(i as f64 * dx, mid_y - f64::from(*amp));
            }
            for (i, amp) in prof.iter().enumerate().rev() {
                cr.line_to(i as f64 * dx, mid_y + f64::from(*amp));
            }
            cr.close_path();
            let _ = cr.fill();
        }

        let specs = [
            (0usize, 1.0_f64, 0.50_f64),
            (1, 1.55, 0.94),
            (2, 1.15, 0.72),
            (3, 1.0, 0.66),
        ];
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        for (idx, stroke_w, alpha) in specs {
            let prof = &profiles[idx];
            let top = make_grad(alpha * intensity);
            let bot = make_grad(alpha * intensity * 0.58);
            for (sign, grad, lw) in [(-1.0_f64, &top, stroke_w), (1.0, &bot, stroke_w * 0.82)] {
                let _ = cr.set_source(grad);
                cr.set_line_width(lw);
                cr.new_path();
                cr.move_to(0.0, mid_y + sign * f64::from(prof[0]));
                for (i, amp) in prof.iter().enumerate().skip(1) {
                    cr.line_to(i as f64 * dx, mid_y + sign * f64::from(*amp));
                }
                let _ = cr.stroke();
            }
        }
    };

    if clamped <= 0.002 && !show_playhead {
        paint_strata(0.92);
        return;
    }

    let split_x = (clamped * w).clamp(1.0, (w - 1.0).max(1.0));
    let _ = cr.save();
    cr.rectangle(split_x, 0.0, (w - split_x).max(0.0), h);
    cr.clip();
    paint_strata(0.42);
    let _ = cr.restore();

    if split_x > 0.0 {
        let _ = cr.save();
        cr.rectangle(0.0, 0.0, split_x, h);
        cr.clip();
        paint_strata(1.0);
        let _ = cr.restore();
    }

    if show_playhead || clamped < 0.998 {
        let (r, g, b) = rgb_f64(0xF4F4F6);
        cr.set_source_rgba(r, g, b, 0.88);
        cr.set_line_width(1.5);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.new_path();
        cr.move_to(split_x, 3.0);
        cr.line_to(split_x, h - 3.0);
        let _ = cr.stroke();
    }
}
