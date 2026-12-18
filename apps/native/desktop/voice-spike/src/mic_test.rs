//! Explicit, local-only microphone comparison. No HTTP, SFU or persistent PCM.

use super::input_processing::{
    InputProcessing, ProcessedVoice, VoiceProcessor, apply_voice_contour,
};
use super::{input_listed, select_device};
use libwebrtc::audio_frame::AudioFrame;
use libwebrtc::audio_source::{AudioSourceOptions, native::NativeAudioSource};
use libwebrtc::audio_stream::native::{NativeAudioStream, NativeAudioStreamOptions};
use libwebrtc::media_stream_track::MediaStreamTrack;
use libwebrtc::peer_connection::{
    AnswerOptions, OfferOptions, PeerConnection, PeerConnectionState,
};
use libwebrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
use libwebrtc::peer_connection_factory::{
    ContinualGatheringPolicy, PeerConnectionFactory, RtcConfiguration,
};
use libwebrtc::rtp_sender::RtpSender;
use libwebrtc::rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const RATE: u32 = 48_000;
const FRAME: usize = 480;
const CAPTURE_INITIALIZATION_ERROR: &str =
    "Microphone could not initialize. Check microphone access or choose another input.";
pub const CAPTURE_START_ERROR: &str =
    "Microphone could not start. Check microphone access or choose another input.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackToken(u64);

#[derive(Clone)]
pub struct MicTestControl {
    devices: Arc<Mutex<TestDevices>>,
    stopped: Arc<AtomicBool>,
    live_enabled: Arc<AtomicBool>,
    finish_recording: Arc<AtomicBool>,
    playback_generation: Arc<AtomicU64>,
    /// RMS of the latest recorded frame, as f32 bits.
    input_level: Arc<AtomicU32>,
    /// Playback progress (0.0..=1.0) of the active sample, as f32 bits.
    playback_progress: Arc<AtomicU32>,
    /// Live output volume percent (0–200) applied during sample playback.
    playback_volume: Arc<AtomicU16>,
    /// A voice message ended early because its input went away.
    input_lost: Arc<AtomicBool>,
    /// Where a voice message's processed frames also go as they are
    /// recorded (live dictation).
    voice_frames: Arc<Mutex<Option<std::sync::mpsc::Sender<Vec<i16>>>>>,
    /// Wakes `live_task` when the live capture gate changes or cancels.
    gate_notify: Arc<tokio::sync::Notify>,
    /// Wakes the recording loop immediately when `finish_recording` or `cancel` is called.
    finish_notify: Arc<tokio::sync::Notify>,
    /// Wakes the playback loop immediately when playback stops or is superseded.
    playback_notify: Arc<tokio::sync::Notify>,
}

struct TestDevices {
    input: Option<PeerConnectionFactory>,
    output: Option<PeerConnectionFactory>,
    sender: Option<PeerConnection>,
    receiver: Option<PeerConnection>,
    capture_track: Option<MediaStreamTrack>,
    playback: Option<NativeAudioSource>,
    input_acquired: bool,
    output_acquired: bool,
    released: bool,
    capture_epoch: u64,
    bound_epoch: Option<u64>,
    previously_live: bool,
    fresh_on_reopen: bool,
}

impl TestDevices {
    fn ensure_factories(&mut self) -> (&PeerConnectionFactory, &PeerConnectionFactory) {
        if self.input.is_none() {
            // Local microphone loopback never leaves this host; restrict ICE to
            // loopback instead of probing every NIC/VPN/virtual adapter.
            let input = PeerConnectionFactory::loopback_only();
            input.set_adm_recording_enabled(false);
            input.set_adm_playout_enabled(false);
            self.input = Some(input);
        }
        if self.output.is_none() {
            let output = PeerConnectionFactory::loopback_only();
            output.set_adm_recording_enabled(false);
            output.set_adm_playout_enabled(false);
            self.output = Some(output);
        }
        (self.input.as_ref().unwrap(), self.output.as_ref().unwrap())
    }
}

impl MicTestControl {
    /// Create the stop handle synchronously, before the worker begins setup.
    /// Constructing it does not acquire an ADM, touch WebRTC's worker thread,
    /// or start capture, so UI threads never block here.
    pub fn new() -> Self {
        Self {
            devices: Arc::new(Mutex::new(TestDevices {
                input: None,
                output: None,
                sender: None,
                receiver: None,
                capture_track: None,
                playback: None,
                input_acquired: false,
                output_acquired: false,
                released: false,
                capture_epoch: 0,
                bound_epoch: None,
                previously_live: false,
                fresh_on_reopen: false,
            })),
            stopped: Arc::new(AtomicBool::new(false)),
            live_enabled: Arc::new(AtomicBool::new(false)),
            finish_recording: Arc::new(AtomicBool::new(false)),
            playback_generation: Arc::new(AtomicU64::new(0)),
            input_level: Arc::new(AtomicU32::new(0)),
            playback_progress: Arc::new(AtomicU32::new(0)),
            playback_volume: Arc::new(AtomicU16::new(100)),
            input_lost: Arc::new(AtomicBool::new(false)),
            voice_frames: Arc::new(Mutex::new(None)),
            gate_notify: Arc::new(tokio::sync::Notify::new()),
            finish_notify: Arc::new(tokio::sync::Notify::new()),
            playback_notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(crate) fn gate_notify(&self) -> &tokio::sync::Notify {
        &self.gate_notify
    }

    /// Also sends each processed 48 kHz frame of the voice message to
    /// `frames` as it is recorded. Call before recording starts.
    pub fn stream_voice_message(&self, frames: std::sync::mpsc::Sender<Vec<i16>>) {
        if let Ok(mut slot) = self.voice_frames.lock() {
            *slot = Some(frames);
        }
    }

    /// Whether a voice message stopped by itself because its input went
    /// away; what it had recorded is kept.
    pub fn input_lost(&self) -> bool {
        self.input_lost.load(Ordering::Acquire)
    }

    /// RMS (0–1) of the most recent captured frame while recording, else 0.
    pub fn input_level(&self) -> f32 {
        f32::from_bits(self.input_level.load(Ordering::Acquire))
    }

    /// Playback progress (0–1) of the currently playing sample, else 0.
    pub fn playback_progress(&self) -> f32 {
        f32::from_bits(self.playback_progress.load(Ordering::Acquire))
    }

    /// Updates live output volume (0–200%) for active sample playback.
    pub fn set_playback_volume(&self, percent: u16) {
        self.playback_volume
            .store(percent.min(200), Ordering::Release);
    }

    pub fn playback_volume(&self) -> u16 {
        self.playback_volume.load(Ordering::Acquire)
    }

    fn set_playback_progress(&self, progress: f32) {
        self.playback_progress
            .store(progress.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    }

    fn set_input_level(&self, pcm: &[i16]) {
        let level = if pcm.is_empty() {
            0.0
        } else {
            (pcm.iter()
                .map(|value| (f32::from(*value) / 32_768.0).powi(2))
                .sum::<f32>()
                / pcm.len() as f32)
                .sqrt()
        };
        self.input_level.store(level.to_bits(), Ordering::Release);
    }

    /// Clears the finish flag before reusing an open session for a fresh take.
    pub fn reset_finish_recording(&self) {
        self.finish_recording.store(false, Ordering::Release);
    }

    pub fn finish_recording(&self) {
        self.finish_recording.store(true, Ordering::Release);
        self.finish_notify.notify_waiters();
    }

    /// Call synchronously at the explicit Play action, before enqueueing the
    /// worker command. Stop invalidates even a play that has not been polled.
    pub fn prepare_playback(&self) -> PlaybackToken {
        let token = PlaybackToken(self.playback_generation.fetch_add(1, Ordering::AcqRel) + 1);
        self.playback_notify.notify_waiters();
        token
    }

    /// Stop output synchronously without discarding the recording or peers.
    /// A later explicit `play` starts a new generation of the same sample.
    pub fn stop_playback(&self) {
        self.playback_generation.fetch_add(1, Ordering::AcqRel);
        self.set_playback_progress(0.0);
        self.playback_notify.notify_waiters();
        if let Ok(devices) = self.devices.lock() {
            if let Some(source) = &devices.playback {
                source.clear_buffer();
            }
            if !devices.released
                && let Some(output) = &devices.output
            {
                output.set_adm_playout_enabled(false);
            }
        }
    }

    /// Non-blocking UI-thread variant of [`stop_playback`]: invalidates the
    /// active playback immediately via atomics and performs ADM/buffer cleanup
    /// off the UI thread so WebRTC's worker thread can never freeze the window.
    pub fn stop_playback_nonblocking(&self) {
        self.stop_playback_with_progress(0.0);
    }

    /// Non-blocking stop that preserves the playhead at `target_progress` so
    /// seeking or switching Natural/Enhanced never flashes the playhead to 0.
    pub fn stop_playback_for_seek(&self, target_progress: f32) {
        self.stop_playback_with_progress(target_progress);
    }

    fn stop_playback_with_progress(&self, progress: f32) {
        let stop_gen = self.playback_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.set_playback_progress(progress);
        self.playback_notify.notify_waiters();
        let control = self.clone();
        let _ = std::thread::Builder::new()
            .name("caper-mic-stop-playback".into())
            .spawn(move || {
                if let Ok(devices) = control.devices.lock() {
                    // If a newer playback already started, do not clear its buffer or mute output.
                    if control.playback_generation.load(Ordering::Acquire) != stop_gen {
                        return;
                    }
                    if let Some(source) = &devices.playback {
                        source.clear_buffer();
                    }
                    if !devices.released
                        && let Some(output) = &devices.output
                    {
                        output.set_adm_playout_enabled(false);
                    }
                }
            });
    }

    /// Non-blocking UI-thread variant of [`cancel`]: immediately flips atomic
    /// stop flags and performs peer/ADM teardown on a background thread so
    /// closing Settings or switching devices never freezes the UI thread.
    pub fn cancel_nonblocking(&self) {
        self.stopped.store(true, Ordering::Release);
        self.live_enabled.store(false, Ordering::Release);
        self.finish_recording.store(true, Ordering::Release);
        self.playback_generation.fetch_add(1, Ordering::AcqRel);
        self.set_playback_progress(0.0);
        self.gate_notify.notify_waiters();
        self.finish_notify.notify_waiters();
        self.playback_notify.notify_waiters();
        let control = self.clone();
        let _ = std::thread::Builder::new()
            .name("caper-mic-cancel".into())
            .spawn(move || control.cancel());
    }

    /// The caller may invoke this from the UI thread during any await.
    pub fn cancel(&self) {
        self.stopped.store(true, Ordering::Release);
        self.live_enabled.store(false, Ordering::Release);
        self.finish_recording.store(true, Ordering::Release);
        self.set_playback_progress(0.0);
        self.gate_notify.notify_waiters();
        self.finish_notify.notify_waiters();
        self.playback_notify.notify_waiters();
        let dropped = if let Ok(mut devices) = self.devices.lock() {
            devices.capture_epoch = devices.capture_epoch.wrapping_add(1);
            devices.bound_epoch = None;
            self.playback_generation.fetch_add(1, Ordering::AcqRel);
            if devices.released {
                self.gate_notify.notify_waiters();
                return;
            }
            if let Some(track) = &devices.capture_track {
                track.set_enabled(false);
            }
            if let Some(input) = &devices.input {
                input.stop_recording();
                input.set_adm_recording_enabled(false);
            }
            if let Some(output) = &devices.output {
                output.set_adm_playout_enabled(false);
            }
            if let Some(source) = &devices.playback {
                source.clear_buffer();
            }
            if let Some(peer) = devices.sender.take() {
                peer.close();
            }
            if let Some(peer) = devices.receiver.take() {
                peer.close();
            }
            if devices.input_acquired
                && let Some(input) = &devices.input
            {
                input.release_platform_adm();
            }
            if devices.output_acquired
                && let Some(output) = &devices.output
            {
                output.release_platform_adm();
            }
            devices.released = true;
            Some((
                devices.capture_track.take(),
                devices.playback.take(),
                devices.input.take(),
                devices.output.take(),
            ))
        } else {
            None
        };
        drop(dropped);
        self.gate_notify.notify_waiters();
    }

    fn ensure_active(&self) -> Result<(), String> {
        if self.stopped.load(Ordering::Acquire) {
            Err("microphone test was stopped".into())
        } else {
            Ok(())
        }
    }

    fn playback_current(&self, generation: u64) -> Result<bool, String> {
        self.ensure_active()?;
        Ok(self.playback_generation.load(Ordering::Acquire) == generation)
    }

    fn change_live_gate(&self, devices: &mut TestDevices, enabled: bool) {
        if self.live_enabled.swap(enabled, Ordering::AcqRel) != enabled {
            devices.capture_epoch = devices.capture_epoch.wrapping_add(1);
            if !enabled || devices.previously_live {
                devices.bound_epoch = None;
            }
            self.gate_notify.notify_waiters();
        }
    }

    /// Published microphone capture requires a new private peer on reopen;
    /// a local comparison recording may restart its own selected input.
    pub(crate) fn require_fresh_on_reopen(&self) -> Result<(), String> {
        self.devices
            .lock()
            .map_err(|_| "local capture unavailable")?
            .fresh_on_reopen = true;
        Ok(())
    }

    pub(crate) fn set_live_recording(&self, enabled: bool) -> Result<(), String> {
        let mut devices = self
            .devices
            .lock()
            .map_err(|_| "local capture unavailable")?;
        if devices.released || self.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        if !enabled {
            self.change_live_gate(&mut devices, false);
            if let Some(track) = &devices.capture_track {
                track.set_enabled(false);
            }
            if let Some(input) = &devices.input {
                input.stop_recording();
                input.set_adm_recording_enabled(false);
            }
            return Ok(());
        }
        if self.live_enabled.load(Ordering::Acquire) {
            return Ok(());
        }
        self.change_live_gate(&mut devices, true);
        if devices.previously_live && devices.fresh_on_reopen {
            // Do not reopen the previous APM/encoder/decoder generation. The
            // live task must bind a fresh pair of private peers first.
            return Ok(());
        }
        self.start_capture(&mut devices)
    }

    /// Commit a capture epoch only after both ADM startup stages succeed.
    /// Failure must close the requested gate too, or a retry is skipped as
    /// "already enabled" even though the microphone never started.
    fn start_capture(&self, devices: &mut TestDevices) -> Result<(), String> {
        let result = (|| {
            let track = devices
                .capture_track
                .as_ref()
                .ok_or("local capture is not ready")?;
            let input = devices.input.as_ref().ok_or("local capture is not ready")?;
            input.set_adm_recording_enabled(true);
            if !input.init_recording() {
                return Err(CAPTURE_INITIALIZATION_ERROR.into());
            }
            if !input.start_recording() {
                return Err(CAPTURE_START_ERROR.into());
            }
            track.set_enabled(true);
            devices.bound_epoch = Some(devices.capture_epoch);
            devices.previously_live = true;
            self.gate_notify.notify_waiters();
            Ok(())
        })();
        if result.is_err() {
            self.change_live_gate(devices, false);
            devices.bound_epoch = None;
            if let Some(track) = &devices.capture_track {
                track.set_enabled(false);
            }
            if let Some(input) = &devices.input {
                input.stop_recording();
                input.set_adm_recording_enabled(false);
            }
            self.gate_notify.notify_waiters();
        }
        result
    }

    pub(crate) fn live_recording_enabled(&self) -> bool {
        self.live_enabled.load(Ordering::Acquire) && !self.stopped.load(Ordering::Acquire)
    }

    pub(crate) fn live_epoch(&self) -> Option<u64> {
        let devices = self.devices.lock().ok()?;
        (self.live_recording_enabled()
            && !devices.released
            && devices.bound_epoch == Some(devices.capture_epoch))
        .then_some(devices.capture_epoch)
    }

    /// A cancelled control is stopped for good; nothing can reopen it.
    pub(crate) fn is_cancelled(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub(crate) fn requested_epoch(&self) -> Option<u64> {
        let devices = self.devices.lock().ok()?;
        (self.live_recording_enabled() && !devices.released).then_some(devices.capture_epoch)
    }

    /// Close the entire old private capture path and construct a fresh ADM.
    /// The old receiver/decoder is never attached to the new stream.
    pub(crate) fn retire_capture(&self, epoch: u64) -> Result<(), String> {
        let mut devices = self
            .devices
            .lock()
            .map_err(|_| "local capture unavailable")?;
        if devices.released
            || self.stopped.load(Ordering::Acquire)
            || devices.capture_epoch != epoch
        {
            return Err("microphone capture changed".into());
        }
        devices.bound_epoch = None;
        self.gate_notify.notify_waiters();
        if let Some(track) = devices.capture_track.take() {
            track.set_enabled(false);
        }
        if let Some(input) = &devices.input {
            input.stop_recording();
            input.set_adm_recording_enabled(false);
        }
        if let Some(sender) = devices.sender.take() {
            sender.close();
        }
        if let Some(receiver) = devices.receiver.take() {
            receiver.close();
        }
        if devices.input_acquired
            && let Some(input) = &devices.input
        {
            input.release_platform_adm();
            devices.input_acquired = false;
        }
        let input = PeerConnectionFactory::loopback_only();
        input.set_adm_recording_enabled(false);
        input.set_adm_playout_enabled(false);
        devices.input = Some(input);
        if devices.output_acquired
            && let Some(output) = &devices.output
        {
            output.release_platform_adm();
            devices.output_acquired = false;
        }
        let output = PeerConnectionFactory::loopback_only();
        output.set_adm_recording_enabled(false);
        output.set_adm_playout_enabled(false);
        devices.output = Some(output);
        Ok(())
    }

    pub(crate) fn bind_capture(&self, epoch: u64) -> Result<bool, String> {
        let mut devices = self
            .devices
            .lock()
            .map_err(|_| "local capture unavailable")?;
        if devices.released
            || self.stopped.load(Ordering::Acquire)
            || devices.capture_epoch != epoch
            || !self.live_enabled.load(Ordering::Acquire)
        {
            return Ok(false);
        }
        self.start_capture(&mut devices)?;
        Ok(true)
    }

    /// The zero-buffer source writes synchronously while holding the same
    /// device gate used by mute, route selection and cancel. A stale frame
    /// cannot pass a Boolean false→true transition from a different epoch.
    pub(crate) fn publish_if_current(
        &self,
        source: &NativeAudioSource,
        frame: &AudioFrame<'_>,
        epoch: u64,
    ) -> Result<bool, String> {
        let devices = self
            .devices
            .lock()
            .map_err(|_| "local capture unavailable")?;
        if !self.live_recording_enabled()
            || devices.released
            || devices.bound_epoch != Some(epoch)
            || devices.capture_epoch != epoch
        {
            return Ok(false);
        }
        source
            .capture_frame_direct(frame)
            .map_err(|error| error.to_string())?;
        Ok(true)
    }

    pub(crate) fn select_default_input(&self) -> Result<(), String> {
        self.route_input(
            |factory| factory.select_default_recording_device(),
            "system default microphone is unavailable",
        )
    }

    pub(crate) fn select_input(&self, guid: &str) -> Result<(), String> {
        self.route_input(
            |factory| select_device(factory, guid, true),
            "selected microphone is unavailable",
        )
    }

    fn route_input(
        &self,
        select: impl FnOnce(&PeerConnectionFactory) -> bool,
        error: &'static str,
    ) -> Result<(), String> {
        let mut devices = self
            .devices
            .lock()
            .map_err(|_| "local capture unavailable")?;
        if devices.released || self.stopped.load(Ordering::Acquire) {
            return Err("voice call was stopped".into());
        }
        let was_live = self.live_enabled.load(Ordering::Acquire);
        self.change_live_gate(&mut devices, false);
        if !was_live {
            devices.capture_epoch = devices.capture_epoch.wrapping_add(1);
            devices.bound_epoch = None;
            self.gate_notify.notify_waiters();
        }
        if let Some(track) = &devices.capture_track {
            track.set_enabled(false);
        }
        let (input, _) = devices.ensure_factories();
        input.stop_recording();
        input.set_adm_recording_enabled(false);
        if !select(input) {
            return Err(error.into());
        }
        if was_live {
            self.change_live_gate(&mut devices, true);
            if !devices.fresh_on_reopen {
                self.start_capture(&mut devices)?;
            }
        }
        Ok(())
    }

    fn register_peers(
        &self,
        sender: &PeerConnection,
        receiver: &PeerConnection,
    ) -> Result<(), String> {
        let mut devices = self
            .devices
            .lock()
            .map_err(|_| "microphone test unavailable")?;
        if self.ensure_active().is_err() || devices.released {
            drop(devices);
            sender.close();
            receiver.close();
            return Err("microphone test was stopped".into());
        }
        devices.sender = Some(sender.clone());
        devices.receiver = Some(receiver.clone());
        Ok(())
    }
}

pub struct MicSample {
    /// Captured locally at 48 kHz mono. Never sent to an API or logged.
    pub natural: Vec<i16>,
    pub enhanced: Vec<i16>,
    pub sample_rate: u32,
    #[cfg(test)]
    pub(crate) raw_fixture: Vec<i16>,
}

pub struct MicTest {
    control: MicTestControl,
    sender: RtpSender,
    microphone: MediaStreamTrack,
    stream: NativeAudioStream,
    playback: NativeAudioSource,
    input_guid: Option<String>,
    output_guid: Option<String>,
    sample: Option<MicSample>,
    /// Kept in memory only while this test lives, so a changed gain or
    /// strength can prepare a new comparison without recording again.
    raw: Vec<i16>,
    /// Gain percent used to produce `sample.natural`, so strength-only changes
    /// can skip neural denoising and re-apply only the fast voice contour.
    natural_gain_percent: Option<u16>,
    /// Reusable denoiser session kept alive across gain changes so ONNX is
    /// never reloaded from memory while tweaking sliders.
    processor: Option<ProcessedVoice>,
    cancel_on_drop: bool,
}

enum StreamChunk {
    Samples(Vec<i16>),
    Reset,
}

fn denoise_with_processor(
    processor: &mut ProcessedVoice,
    raw: &[i16],
    gain_percent: u16,
) -> Result<Vec<i16>, String> {
    let delay = processor.has_frame_delay();
    let mut clean = Vec::with_capacity(raw.len());
    let mut skipped_prime = false;
    for chunk in raw.chunks(FRAME) {
        let mut frame = [0; FRAME];
        frame[..chunk.len()].copy_from_slice(chunk);
        let natural = processor.denoise_hop_pcm(&frame, gain_percent)?;
        if delay && !skipped_prime {
            skipped_prime = true;
            continue;
        }
        clean.extend_from_slice(&natural[..chunk.len()]);
    }
    if delay && skipped_prime {
        let tail_len = raw.len().saturating_sub(clean.len()).min(FRAME);
        if tail_len > 0 {
            let natural = processor.denoise_hop_pcm(&[0; FRAME], gain_percent)?;
            clean.extend_from_slice(&natural[..tail_len]);
        }
    }
    Ok(clean)
}

fn contour_for_gain(natural: &[i16], gain_percent: u16, strength: u8) -> Vec<i16> {
    if gain_percent == 0 {
        vec![0; natural.len()]
    } else {
        apply_voice_contour(natural, strength)
    }
}

/// Maps a 0–200% output volume slider to a perceptual linear gain multiplier.
/// 0–100% uses a quadratic taper so 50% sounds roughly half as loud (-12 dB)
/// and 20% is genuinely quiet (-28 dB); 100–200% boosts smoothly up to +6 dB.
pub fn perceptual_output_gain(percent: u16) -> f32 {
    let clamped = percent.min(200);
    if clamped == 0 {
        0.0
    } else if clamped <= 100 {
        let t = f32::from(clamped) / 100.0;
        t * t
    } else {
        f32::from(clamped) / 100.0
    }
}

/// Mirrors web's silence check: no processed sample above 0.001 full scale.
pub fn audible(pcm: &[i16]) -> bool {
    pcm.iter().any(|value| value.unsigned_abs() > 32)
}

fn process_sample_with(
    processor: &mut ProcessedVoice,
    raw: &[i16],
    gain_percent: u16,
    strength: u8,
) -> Result<(Vec<i16>, Vec<i16>), String> {
    let clean = denoise_with_processor(processor, raw, gain_percent)?;
    let enhanced = contour_for_gain(&clean, gain_percent, strength);
    Ok((clean, enhanced))
}

#[cfg(test)]
fn process_sample(
    raw: &[i16],
    gain_percent: u16,
    strength: u8,
) -> Result<(Vec<i16>, Vec<i16>), String> {
    let mut processor = ProcessedVoice::new();
    process_sample_with(&mut processor, raw, gain_percent, strength)
}

/// One captured voice-message frame through the call's chain: what a call
/// publishes (`enhanced`), hop by hop, padding a short last hop.
fn process_voice_message(
    processor: &mut ProcessedVoice,
    pcm: &[i16],
    settings: InputProcessing,
) -> Result<Vec<i16>, String> {
    let mut processed = Vec::with_capacity(pcm.len());
    for chunk in pcm.chunks(FRAME) {
        let mut frame = [0; FRAME];
        frame[..chunk.len()].copy_from_slice(chunk);
        let (_, enhanced) = processor.process(&frame, settings)?;
        processed.extend_from_slice(&enhanced[..chunk.len()]);
    }
    Ok(processed)
}

/// The fallback without processing: the input gain alone, as before.
fn unprocessed_voice_message(pcm: &[i16], settings: InputProcessing) -> Vec<i16> {
    VoiceProcessor::default().process(
        pcm,
        InputProcessing {
            strength: 0,
            ..settings
        },
    )
}

impl MicTest {
    /// Whether the input this capture was opened on by name has left the
    /// device list. The system default has no name to look for.
    fn input_unlisted(&self) -> bool {
        let Some(guid) = self.input_guid.as_deref() else {
            return false;
        };
        self.control.devices.lock().is_ok_and(|devices| {
            !devices.released
                && devices
                    .input
                    .as_ref()
                    .is_some_and(|input| !input_listed(input, guid))
        })
    }

    pub(crate) async fn next_live_frame(&mut self) -> Option<AudioFrame<'static>> {
        self.stream.next_frame().await
    }

    pub(crate) fn reset_live_stream(&mut self) {
        let track = self.stream.track();
        self.stream.close();
        self.stream = NativeAudioStream::with_options(
            track,
            RATE as i32,
            1,
            NativeAudioStreamOptions {
                queue_size_frames: Some(8),
            },
        );
    }

    /// The caller has already fenced publication. Detach this private
    /// decoder before negotiating a new sender/receiver and input ADM.
    pub(crate) fn retire_for_reconnect(&mut self) {
        self.stream.close();
        self.cancel_on_drop = false;
    }

    /// Replace the actual private capture transport. A new ADM, device
    /// track, sender, receiver and decoder must all be ready before unmuting.
    pub(crate) async fn reconnect_live(
        &mut self,
        epoch: u64,
        input_guid: Option<&str>,
    ) -> Result<bool, String> {
        self.retire_for_reconnect();
        self.control.retire_capture(epoch)?;
        // An input that cannot open (unplugged, busy, none left) leaves this
        // control usable: the call mutes, and a later unmute retires what
        // this attempt left and tries again.
        let mut replacement = Self::open(self.control.clone(), input_guid, None).await?;
        if self.control.requested_epoch() != Some(epoch) {
            replacement.retire_for_reconnect();
            *self = replacement;
            return Ok(false);
        }
        *self = replacement;
        self.control.bind_capture(epoch)
    }

    /// An explicit user action only: acquires a private ADM and connects two
    /// local WebRTC peers. The output remains disabled until `play` is called.
    pub async fn start(
        control: MicTestControl,
        input_guid: Option<&str>,
        output_guid: Option<&str>,
    ) -> Result<Self, String> {
        let result = Self::open(control.clone(), input_guid, output_guid).await;
        if result.is_err() {
            control.cancel();
        }
        result
    }

    /// `start` without its cancel on failure.
    async fn open(
        control: MicTestControl,
        input_guid: Option<&str>,
        output_guid: Option<&str>,
    ) -> Result<Self, String> {
        let (input, output) = {
            let mut devices = control
                .devices
                .lock()
                .map_err(|_| "microphone test unavailable")?;
            control.ensure_active()?;
            let (input, output) = devices.ensure_factories();
            let (input, output) = (input.clone(), output.clone());
            if !input.acquire_platform_adm() {
                return Err("microphone is unavailable".into());
            }
            devices.input_acquired = true;
            (input, output)
        };
        Self::connect(input, output, control, input_guid, output_guid).await
    }

    async fn connect(
        input: PeerConnectionFactory,
        output: PeerConnectionFactory,
        control: MicTestControl,
        input_guid: Option<&str>,
        output_guid: Option<&str>,
    ) -> Result<Self, String> {
        // WebRTC initially chooses the communications default on Windows.
        // Caper's "System default" picker chooses the normal system default;
        // resolve it explicitly here as well, including after a fresh reopen.
        let routed = match input_guid {
            Some(guid) => select_device(&input, guid, true),
            None => input.select_default_recording_device(),
        };
        if !routed {
            return Err(if input_guid.is_some() {
                "selected microphone is unavailable".into()
            } else {
                "system default microphone is unavailable".into()
            });
        }
        let mut config = RtcConfiguration::default();
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        let sender = input
            .create_peer_connection(config.clone())
            .map_err(|error| error.to_string())?;
        let receiver = match output.create_peer_connection(config) {
            Ok(receiver) => receiver,
            Err(error) => {
                sender.close();
                return Err(error.to_string());
            }
        };
        control.register_peers(&sender, &receiver)?;
        let microphone = input.create_device_audio_track("caper-local-mic-test");
        microphone.set_enabled(false);
        {
            let mut devices = control
                .devices
                .lock()
                .map_err(|_| "local capture unavailable")?;
            control.ensure_active()?;
            devices.capture_track = Some(microphone.clone().into());
        }
        let transceiver = sender
            .add_transceiver(
                microphone.clone().into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["local-mic-test".into()],
                    send_encodings: vec![],
                },
            )
            .map_err(|error| error.to_string())?;
        let (tracks_tx, mut tracks_rx) = mpsc::unbounded_channel();
        receiver.on_track(Some(Box::new(move |event| {
            if let MediaStreamTrack::Audio(track) = event.track {
                let _ = tracks_tx.send(track);
            }
        })));
        let (to_receiver, mut receiver_candidates) = mpsc::unbounded_channel();
        let (to_sender, mut sender_candidates) = mpsc::unbounded_channel();
        sender.on_ice_candidate(Some(Box::new(move |candidate| {
            let _ = to_receiver.send(candidate);
        })));
        receiver.on_ice_candidate(Some(Box::new(move |candidate| {
            let _ = to_sender.send(candidate);
        })));
        let offer = sender
            .create_offer(OfferOptions::default())
            .await
            .map_err(|error| error.to_string())?;
        sender
            .set_local_description(offer.clone())
            .await
            .map_err(|error| error.to_string())?;
        receiver
            .set_remote_description(offer)
            .await
            .map_err(|error| error.to_string())?;
        let answer = receiver
            .create_answer(AnswerOptions::default())
            .await
            .map_err(|error| error.to_string())?;
        receiver
            .set_local_description(answer.clone())
            .await
            .map_err(|error| error.to_string())?;
        sender
            .set_remote_description(answer)
            .await
            .map_err(|error| error.to_string())?;
        let state_notify = Arc::new(tokio::sync::Notify::new());
        let sender_notify = state_notify.clone();
        sender.on_connection_state_change(Some(Box::new(move |_| sender_notify.notify_one())));
        let receiver_notify = state_notify.clone();
        receiver.on_connection_state_change(Some(Box::new(move |_| receiver_notify.notify_one())));
        let connected = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let state_changed = state_notify.notified();
                tokio::pin!(state_changed);
                state_changed.as_mut().enable();
                control.ensure_active()?;
                if sender.connection_state() == PeerConnectionState::Connected && receiver.connection_state() == PeerConnectionState::Connected {
                    return Ok::<_, String>(());
                }
                tokio::select! {
                    Some(candidate) = sender_candidates.recv() => sender.add_ice_candidate(candidate).await.map_err(|error| error.to_string())?,
                    Some(candidate) = receiver_candidates.recv() => receiver.add_ice_candidate(candidate).await.map_err(|error| error.to_string())?,
                    () = &mut state_changed => {},
                    () = control.gate_notify().notified() => {},
                }
            }
        }).await.map_err(|_| "local microphone test connection timed out".to_owned())?;
        sender.on_connection_state_change(None);
        receiver.on_connection_state_change(None);
        connected?;
        let track = tokio::time::timeout(Duration::from_secs(2), tracks_rx.recv())
            .await
            .map_err(|_| "local microphone test track timed out".to_owned())?
            .ok_or_else(|| "local microphone test track ended".to_owned())?;
        let stream = NativeAudioStream::with_options(
            track,
            RATE as i32,
            1,
            NativeAudioStreamOptions {
                queue_size_frames: Some(8),
            },
        );
        let playback = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
        {
            let mut devices = control
                .devices
                .lock()
                .map_err(|_| "microphone test unavailable")?;
            control.ensure_active()?;
            devices.playback = Some(playback.clone());
        }
        Ok(Self {
            control,
            sender: transceiver.sender(),
            microphone: microphone.into(),
            stream,
            playback,
            input_guid: input_guid.map(str::to_owned),
            output_guid: output_guid.map(str::to_owned),
            sample: None,
            raw: Vec::new(),
            natural_gain_percent: None,
            processor: None,
            cancel_on_drop: true,
        })
    }

    /// A voice message: the 48 kHz mono capture through the call's
    /// microphone processing (input gain, DPDFNet-8 or RNNoise and the voice
    /// contour at `strength`), so it sounds as the person does in a call. At
    /// most `limit` of audio, until `finish_recording` ends it earlier; the
    /// input level follows the processed audio. If the processing cannot
    /// start or fails, the rest is recorded with the input gain only. No
    /// comparison playback; the caller stops the test afterwards. It opens
    /// its own private ADM, so an active call's capture is left as it is.
    pub async fn record_voice_message(
        &mut self,
        limit: Duration,
        gain_percent: u16,
        strength: u8,
    ) -> Result<Vec<i16>, String> {
        if gain_percent > 200 || strength > 100 {
            return Err("input gain must be 0–200 and processing strength 0–100".into());
        }
        if self.sample.is_some() || !self.raw.is_empty() {
            return Err("recording already completed".into());
        }
        let settings = InputProcessing {
            gain_percent,
            strength,
        };
        let limit = (limit.as_millis() as usize).saturating_mul(RATE as usize) / 1000;
        self.control.set_live_recording(true)?;
        let mut last_frame = Instant::now();
        let mut listed = Instant::now();
        let mut pcm = Vec::new();
        let mut recorded_epoch = None;
        let mut processing = true;
        let mut processor = None;
        let frames = self
            .control
            .voice_frames
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        while pcm.len() < limit {
            self.control.ensure_active()?;
            if self.control.finish_recording.load(Ordering::Acquire) {
                break;
            }
            let epoch = self.control.live_epoch();
            if recorded_epoch != epoch {
                self.reset_live_stream();
                // Old recurrent state must not reach a reopened microphone.
                processor = None;
                recorded_epoch = epoch;
                last_frame = Instant::now();
            }
            if epoch.is_none() {
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
            if processing && processor.is_none() {
                processor = tokio::task::spawn_blocking(ProcessedVoice::new).await.ok();
                if processor.is_none() {
                    processing = false;
                    eprintln!(
                        "Voice message: microphone processing could not start; recording without it"
                    );
                }
                last_frame = Instant::now();
                if self.control.live_epoch() != epoch {
                    continue;
                }
            }
            // A lost input ends the recording as its limit does, keeping what
            // was recorded. An unplugged device can go on "delivering" decoded
            // silence, so a chosen input leaving the device list counts too.
            if listed.elapsed() >= Duration::from_secs(2) {
                listed = Instant::now();
                if !pcm.is_empty() && self.input_unlisted() {
                    self.control.input_lost.store(true, Ordering::Release);
                    break;
                }
            }
            if last_frame.elapsed() >= Duration::from_secs(2) {
                if !pcm.is_empty() {
                    self.control.input_lost.store(true, Ordering::Release);
                    break;
                }
                self.control.cancel();
                return Err("microphone stopped delivering audio".into());
            }
            let frame = tokio::select! {
                _ = self.control.finish_notify.notified() => continue,
                frame = self.stream.next_frame() => frame,
                _ = tokio::time::sleep(Duration::from_millis(20)) => continue,
            };
            match frame {
                Some(frame) => {
                    if self.control.live_epoch() != epoch {
                        continue;
                    }
                    let captured: &[i16] = frame.data.as_ref();
                    let data = match processor.take() {
                        Some(mut engine) => {
                            let input = captured.to_vec();
                            let started = Instant::now();
                            let result = tokio::task::spawn_blocking(move || {
                                let processed =
                                    process_voice_message(&mut engine, &input, settings);
                                (engine, processed)
                            })
                            .await;
                            match result {
                                Ok((mut engine, Ok(data))) => {
                                    // Like a call, sustained lag switches to RNNoise.
                                    engine.observe_wall_time(started.elapsed());
                                    processor = Some(engine);
                                    data
                                }
                                _ => {
                                    processing = false;
                                    eprintln!(
                                        "Voice message: microphone processing failed; recording the rest without it"
                                    );
                                    unprocessed_voice_message(captured, settings)
                                }
                            }
                        }
                        None => unprocessed_voice_message(captured, settings),
                    };
                    let kept = &data[..data.len().min(limit - pcm.len())];
                    pcm.extend_from_slice(kept);
                    if let Some(frames) = &frames {
                        let _ = frames.send(kept.to_vec());
                    }
                    self.control.set_input_level(&data);
                    last_frame = Instant::now();
                }
                None if !pcm.is_empty() => {
                    self.control.input_lost.store(true, Ordering::Release);
                    break;
                }
                None => {
                    self.control.cancel();
                    return Err("microphone stopped delivering audio".into());
                }
            }
        }
        self.control.set_input_level(&[]);
        self.control.set_live_recording(false)?;
        self.control.ensure_active()?;
        Ok(pcm)
    }

    /// Record at most 30 seconds. `finish_recording` can end it earlier.
    pub async fn record(&mut self, strength: u8) -> Result<&MicSample, String> {
        self.record_with_processing(100, strength).await
    }

    /// Natural replay uses gain + denoise, and enhanced additionally applies
    /// the live contour. Raw capture stays in memory only until the test ends.
    pub async fn record_with_processing(
        &mut self,
        gain_percent: u16,
        strength: u8,
    ) -> Result<&MicSample, String> {
        if gain_percent > 200 || strength > 100 {
            return Err("input gain must be 0–200 and processing strength 0–100".into());
        }
        if self.sample.is_some() || !self.raw.is_empty() {
            return Err("recording already completed".into());
        }
        self.control.set_live_recording(true)?;
        // Stream-denoise hops in parallel while recording so clicking Stop
        // produces the comparison in ~10 ms instead of running full ONNX
        // inference offline after recording ends.
        let (stream_tx, stream_rx) = std::sync::mpsc::channel::<StreamChunk>();
        let reused_processor = self.processor.take();
        let denoiser_task = tokio::task::spawn_blocking(move || {
            let mut processor = match reused_processor {
                Some(mut existing) => {
                    existing.reset();
                    existing
                }
                None => ProcessedVoice::new(),
            };
            let mut delay = processor.has_frame_delay();
            let mut skipped_prime = false;
            let mut pending = Vec::<i16>::with_capacity(FRAME * 2);
            let mut clean = Vec::<i16>::new();
            let mut total_len = 0usize;
            let mut result: Result<(), String> = Ok(());
            while let Ok(msg) = stream_rx.recv() {
                match msg {
                    StreamChunk::Reset => {
                        processor.reset();
                        delay = processor.has_frame_delay();
                        skipped_prime = false;
                        pending.clear();
                        clean.clear();
                        total_len = 0;
                        result = Ok(());
                    }
                    StreamChunk::Samples(samples) => {
                        if result.is_err() {
                            continue;
                        }
                        total_len += samples.len();
                        pending.extend_from_slice(&samples);
                        while pending.len() >= FRAME {
                            let hop: [i16; FRAME] = pending[..FRAME].try_into().unwrap();
                            pending.drain(..FRAME);
                            match processor.denoise_hop_pcm(&hop, gain_percent) {
                                Ok(natural) => {
                                    if delay && !skipped_prime {
                                        skipped_prime = true;
                                        continue;
                                    }
                                    clean.extend_from_slice(&natural);
                                }
                                Err(err) => {
                                    result = Err(err);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            if result.is_ok() {
                if !pending.is_empty() {
                    let mut frame = [0i16; FRAME];
                    frame[..pending.len()].copy_from_slice(&pending);
                    match processor.denoise_hop_pcm(&frame, gain_percent) {
                        Ok(natural) => {
                            if delay && !skipped_prime {
                                skipped_prime = true;
                            } else {
                                clean.extend_from_slice(&natural[..pending.len()]);
                            }
                        }
                        Err(err) => result = Err(err),
                    }
                }
                if result.is_ok() && delay && skipped_prime {
                    let tail_len = total_len.saturating_sub(clean.len()).min(FRAME);
                    if tail_len > 0 {
                        match processor.denoise_hop_pcm(&[0; FRAME], gain_percent) {
                            Ok(natural) => clean.extend_from_slice(&natural[..tail_len]),
                            Err(err) => result = Err(err),
                        }
                    }
                }
            }
            (processor, result.map(|()| clean))
        });

        let started = Instant::now();
        let mut last_frame = started;
        let mut natural = Vec::new();
        let mut recorded_epoch = None;
        while started.elapsed() < Duration::from_secs(30) {
            self.control.ensure_active()?;
            if self.control.finish_recording.load(Ordering::Acquire) {
                break;
            }
            let epoch = self.control.live_epoch();
            if recorded_epoch != epoch {
                self.reset_live_stream();
                natural.clear();
                let _ = stream_tx.send(StreamChunk::Reset);
                recorded_epoch = epoch;
                last_frame = Instant::now();
            }
            if epoch.is_none() {
                tokio::select! {
                    _ = self.control.finish_notify.notified() => continue,
                    _ = tokio::time::sleep(Duration::from_millis(20)) => continue,
                }
            }
            if last_frame.elapsed() >= Duration::from_secs(2) {
                self.control.cancel();
                return Err("microphone stopped delivering audio".into());
            }
            let frame = tokio::select! {
                _ = self.control.finish_notify.notified() => continue,
                frame = self.stream.next_frame() => frame,
                _ = tokio::time::sleep(Duration::from_millis(20)) => continue,
            };
            match frame {
                Some(frame) => {
                    if self.control.live_epoch() != epoch {
                        continue;
                    }
                    let slice = frame.data.as_ref();
                    natural.extend_from_slice(slice);
                    let _ = stream_tx.send(StreamChunk::Samples(slice.to_vec()));
                    self.control.set_input_level(slice);
                    last_frame = Instant::now();
                }
                None => {
                    self.control.cancel();
                    return Err("microphone stopped delivering audio".into());
                }
            }
        }
        drop(stream_tx);
        self.control.set_input_level(&[]);
        self.control.set_live_recording(false)?;
        {
            let devices = self
                .control
                .devices
                .lock()
                .map_err(|_| "microphone test unavailable")?;
            self.control.ensure_active()?;
            let playback_track = devices
                .input
                .as_ref()
                .ok_or("microphone test unavailable")?
                .create_audio_track("caper-local-sample", self.playback.clone());
            if let Err(error) = self.sender.set_track(Some(playback_track.into())) {
                drop(devices);
                self.control.cancel();
                return Err(error.to_string());
            }
        }
        if natural.is_empty() {
            self.control.cancel();
            return Err("no microphone audio was recorded".into());
        }
        self.raw = natural;
        let (processor, denoised) = denoiser_task
            .await
            .map_err(|_| "microphone processor stopped")?;
        self.processor = Some(processor);
        let clean = denoised?;
        let enhanced = contour_for_gain(&clean, gain_percent, strength);
        self.control.ensure_active()?;
        self.natural_gain_percent = Some(gain_percent);
        #[cfg(test)]
        let raw_fixture = self.raw.clone();
        self.sample = Some(MicSample {
            natural: clean,
            enhanced,
            sample_rate: RATE,
            #[cfg(test)]
            raw_fixture,
        });
        Ok(self.sample.as_ref().unwrap())
    }

    /// Starts a fresh recording on the already-connected loopback session without
    /// tearing down WebRTC peers or reloading the denoiser, eliminating the
    /// "Connecting…" flash when clicking Record again.
    pub async fn record_again(
        &mut self,
        gain_percent: u16,
        strength: u8,
    ) -> Result<&MicSample, String> {
        self.control.stop_playback();
        {
            let devices = self
                .control
                .devices
                .lock()
                .map_err(|_| "microphone test unavailable")?;
            self.control.ensure_active()?;
            if let Err(error) = self.sender.set_track(Some(self.microphone.clone())) {
                drop(devices);
                self.control.cancel();
                return Err(error.to_string());
            }
        }
        self.sample = None;
        self.raw.clear();
        self.natural_gain_percent = None;
        self.record_with_processing(gain_percent, strength).await
    }

    /// Prepare the natural and enhanced comparison again from the same
    /// recording, for a changed input gain or enhancement strength.
    pub async fn reprocess(
        &mut self,
        gain_percent: u16,
        strength: u8,
    ) -> Result<&MicSample, String> {
        if gain_percent > 200 || strength > 100 {
            return Err("input gain must be 0–200 and processing strength 0–100".into());
        }
        if self.raw.is_empty() {
            return Err("record a sample first".into());
        }
        // Fast path: input gain did not change, so the denoised `natural` PCM is
        // already valid; only re-run the <1 ms voice contour.
        if self.natural_gain_percent == Some(gain_percent)
            && let Some(sample) = self.sample.as_mut()
        {
            self.control.ensure_active()?;
            sample.enhanced = contour_for_gain(&sample.natural, gain_percent, strength);
            return Ok(self.sample.as_ref().unwrap());
        }
        self.prepare(gain_percent, strength).await
    }

    async fn prepare(&mut self, gain_percent: u16, strength: u8) -> Result<&MicSample, String> {
        let raw = std::mem::take(&mut self.raw);
        let existing_processor = self.processor.take();
        let (raw, processor, processed) = tokio::task::spawn_blocking(move || {
            let mut processor = match existing_processor {
                Some(mut existing) => {
                    existing.reset();
                    existing
                }
                None => ProcessedVoice::new(),
            };
            let processed = process_sample_with(&mut processor, &raw, gain_percent, strength);
            (raw, processor, processed)
        })
        .await
        .map_err(|_| "microphone processor stopped")?;
        #[cfg(test)]
        let raw_fixture = raw.clone();
        self.raw = raw;
        self.processor = Some(processor);
        let (natural, enhanced) = processed?;
        self.control.ensure_active()?;
        self.natural_gain_percent = Some(gain_percent);
        self.sample = Some(MicSample {
            natural,
            enhanced,
            sample_rate: RATE,
            #[cfg(test)]
            raw_fixture,
        });
        Ok(self.sample.as_ref().unwrap())
    }

    /// Switch the speaker used for subsequent sample playback without re-recording.
    pub fn set_output_guid(&mut self, output_guid: Option<String>) {
        self.output_guid = output_guid;
    }

    /// Convenience for direct callers; UI commands must prepare at click time
    /// and pass that token to `play_prepared` instead.
    pub async fn play(&self, enhanced: bool, volume_percent: u16) -> Result<(), String> {
        self.play_prepared(enhanced, volume_percent, self.control.prepare_playback())
            .await
    }

    /// Plays the selected sample locally through the chosen output. No network
    /// service sees the PCM. A stopped queued play returns without opening ADM.
    pub async fn play_prepared(
        &self,
        enhanced: bool,
        volume_percent: u16,
        token: PlaybackToken,
    ) -> Result<(), String> {
        self.play_prepared_from(enhanced, volume_percent, token, 0.0)
            .await
    }

    /// Plays the selected sample starting at `start_fraction` (`0.0..=1.0`).
    pub async fn play_prepared_from(
        &self,
        enhanced: bool,
        volume_percent: u16,
        token: PlaybackToken,
        start_fraction: f32,
    ) -> Result<(), String> {
        if volume_percent > 200 {
            return Err("output gain must be 0–200 percent".into());
        }
        self.control.set_playback_volume(volume_percent);
        let sample = self.sample.as_ref().ok_or("record a sample first")?;
        {
            let mut devices = self
                .control
                .devices
                .lock()
                .map_err(|_| "microphone test unavailable")?;
            self.control.ensure_active()?;
            if self.control.playback_generation.load(Ordering::Acquire) != token.0 {
                return Ok(());
            }
            let output = devices
                .output
                .as_ref()
                .ok_or("microphone test unavailable")?
                .clone();
            if !devices.output_acquired {
                if !output.acquire_platform_adm() {
                    return Err("speaker is unavailable".into());
                }
                devices.output_acquired = true;
            }
            let routed = match self.output_guid.as_deref() {
                Some(guid) => select_device(&output, guid, false),
                None => output.select_default_playout_device(),
            };
            if !routed {
                return Err("selected speaker is unavailable".into());
            }
            self.playback.clear_buffer();
            output.set_adm_playout_enabled(true);
        }
        let generation = token.0;
        let pcm = if enhanced {
            &sample.enhanced
        } else {
            &sample.natural
        };
        let total_frames = pcm.len().div_ceil(FRAME).max(1);
        let start_frame = ((start_fraction.clamp(0.0, 0.99) * total_frames as f32).floor()
            as usize)
            .min(total_frames.saturating_sub(1));
        let start_sample = (start_frame * FRAME).min(pcm.len());
        self.control
            .set_playback_progress(start_frame as f32 / total_frames as f32);
        // Approximate WebRTC Opus + NetEq jitter buffer + platform ADM playout
        // pipeline delay (160 ms = 16 × 10 ms frames) so the playhead tracks what
        // is actually leaving the speaker rather than the encoder send side.
        const PLAYOUT_LATENCY_FRAMES: usize = 16;
        let clip_frames = total_frames.saturating_sub(start_frame);
        let result = async {
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            let mut step = 0usize;
            for chunk in pcm[start_sample..].chunks(FRAME) {
                if !self.control.playback_current(generation)? {
                    return Ok(());
                }
                tokio::select! {
                    _ = tick.tick() => {},
                    _ = self.control.playback_notify.notified() => {},
                }
                if !self.control.playback_current(generation)? {
                    return Ok(());
                }
                let gain = perceptual_output_gain(self.control.playback_volume());
                let data: Vec<_> = chunk
                    .iter()
                    .map(|value| {
                        (f32::from(*value) * gain).clamp(f32::from(i16::MIN), f32::from(i16::MAX))
                            as i16
                    })
                    .chain(std::iter::repeat(0))
                    .take(FRAME)
                    .collect();
                let frame = AudioFrame {
                    data: data.into(),
                    sample_rate: RATE,
                    num_channels: 1,
                    samples_per_channel: FRAME as u32,
                };
                self.playback
                    .capture_frame(&frame)
                    .await
                    .map_err(|error| error.to_string())?;
                step += 1;
                let heard_frames = step.saturating_sub(PLAYOUT_LATENCY_FRAMES).min(clip_frames);
                let progress = (start_frame + heard_frames) as f32 / total_frames as f32;
                self.control.set_playback_progress(progress);
            }
            // Feed 500 ms of trailing silence frames so Opus, NetEq jitter buffer,
            // and the platform playout buffer finish draining the spoken tail
            // cleanly instead of cutting off the end of the clip.
            let silence = vec![0i16; FRAME];
            for _ in 0..50 {
                if !self.control.playback_current(generation)? {
                    return Ok(());
                }
                tokio::select! {
                    _ = tick.tick() => {},
                    _ = self.control.playback_notify.notified() => {},
                }
                if !self.control.playback_current(generation)? {
                    return Ok(());
                }
                let frame = AudioFrame {
                    data: silence.as_slice().into(),
                    sample_rate: RATE,
                    num_channels: 1,
                    samples_per_channel: FRAME as u32,
                };
                self.playback
                    .capture_frame(&frame)
                    .await
                    .map_err(|error| error.to_string())?;
                step += 1;
                let heard_frames = step.saturating_sub(PLAYOUT_LATENCY_FRAMES).min(clip_frames);
                let progress = (start_frame + heard_frames) as f32 / total_frames as f32;
                self.control.set_playback_progress(progress);
            }
            self.control.playback_current(generation).map(|_| ())
        }
        .await;
        if self.control.playback_generation.load(Ordering::Acquire) == generation {
            self.control.set_playback_progress(0.0);
        }
        if let Ok(devices) = self.control.devices.lock()
            && !devices.released
            && self.control.playback_generation.load(Ordering::Acquire) == generation
            && let Some(output) = &devices.output
        {
            output.set_adm_playout_enabled(false);
        }
        if result.is_err() {
            self.control.cancel();
        }
        result
    }

    pub fn stop(&self) {
        self.control.cancel();
    }
}

impl Drop for MicTest {
    fn drop(&mut self) {
        if self.cancel_on_drop {
            self.control.cancel();
        }
    }
}

/// Stop handle and live volume for a looped local speaker test.
#[derive(Clone)]
pub struct SpeakerTestControl {
    stopped: Arc<AtomicBool>,
    volume_percent: Arc<AtomicU16>,
}

impl SpeakerTestControl {
    pub fn new(volume_percent: u16) -> Self {
        Self {
            stopped: Arc::new(AtomicBool::new(false)),
            volume_percent: Arc::new(AtomicU16::new(volume_percent.min(200))),
        }
    }

    /// Applies to the next 10 ms frame, like web's live gain node.
    pub fn set_volume(&self, percent: u16) {
        self.volume_percent
            .store(percent.min(200), Ordering::Release);
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

/// Loop 48 kHz mono `pcm` on the chosen output through its own ADM until
/// stopped. The sender and receiver are a private pair on this machine.
pub async fn run_speaker_test(
    control: SpeakerTestControl,
    output_guid: Option<&str>,
    pcm: &[i16],
) -> Result<(), String> {
    if pcm.is_empty() {
        return Err("speaker test sound is unavailable".into());
    }
    let output = PeerConnectionFactory::default();
    output.set_adm_recording_enabled(false);
    output.set_adm_playout_enabled(false);
    if !output.acquire_platform_adm() {
        return Err("speaker is unavailable".into());
    }
    let result = speaker_loop(&control, &output, output_guid, pcm).await;
    output.set_adm_playout_enabled(false);
    output.release_platform_adm();
    result
}

async fn speaker_loop(
    control: &SpeakerTestControl,
    output: &PeerConnectionFactory,
    output_guid: Option<&str>,
    pcm: &[i16],
) -> Result<(), String> {
    let routed = match output_guid {
        Some(guid) => select_device(output, guid, false),
        None => output.select_default_playout_device(),
    };
    if !routed {
        return Err("selected speaker is unavailable".into());
    }
    let input = PeerConnectionFactory::default();
    input.set_adm_recording_enabled(false);
    input.set_adm_playout_enabled(false);
    let mut config = RtcConfiguration::default();
    config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
    let sender = input
        .create_peer_connection(config.clone())
        .map_err(|error| error.to_string())?;
    let receiver = match output.create_peer_connection(config) {
        Ok(receiver) => receiver,
        Err(error) => {
            sender.close();
            return Err(error.to_string());
        }
    };
    let result = speaker_stream(control, output, &input, &sender, &receiver, pcm).await;
    sender.close();
    receiver.close();
    result
}

async fn speaker_stream(
    control: &SpeakerTestControl,
    output: &PeerConnectionFactory,
    input: &PeerConnectionFactory,
    sender: &PeerConnection,
    receiver: &PeerConnection,
    pcm: &[i16],
) -> Result<(), String> {
    let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
    let track = input.create_audio_track("caper-speaker-test", source.clone());
    sender
        .add_transceiver(
            track.into(),
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::SendOnly,
                stream_ids: vec!["local-speaker-test".into()],
                send_encodings: vec![],
            },
        )
        .map_err(|error| error.to_string())?;
    let (tracks_tx, mut tracks_rx) = mpsc::unbounded_channel();
    receiver.on_track(Some(Box::new(move |event| {
        let _ = tracks_tx.send(event.track);
    })));
    let (to_receiver, mut receiver_candidates) = mpsc::unbounded_channel();
    let (to_sender, mut sender_candidates) = mpsc::unbounded_channel();
    sender.on_ice_candidate(Some(Box::new(move |candidate| {
        let _ = to_receiver.send(candidate);
    })));
    receiver.on_ice_candidate(Some(Box::new(move |candidate| {
        let _ = to_sender.send(candidate);
    })));
    let offer = sender
        .create_offer(OfferOptions::default())
        .await
        .map_err(|error| error.to_string())?;
    sender
        .set_local_description(offer.clone())
        .await
        .map_err(|error| error.to_string())?;
    receiver
        .set_remote_description(offer)
        .await
        .map_err(|error| error.to_string())?;
    let answer = receiver
        .create_answer(AnswerOptions::default())
        .await
        .map_err(|error| error.to_string())?;
    receiver
        .set_local_description(answer.clone())
        .await
        .map_err(|error| error.to_string())?;
    sender
        .set_remote_description(answer)
        .await
        .map_err(|error| error.to_string())?;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if control.is_stopped() {
                return Ok(());
            }
            if sender.connection_state() == PeerConnectionState::Connected
                && receiver.connection_state() == PeerConnectionState::Connected
            {
                return Ok::<_, String>(());
            }
            tokio::select! {
                Some(candidate) = sender_candidates.recv() => add_candidate(sender, candidate).await?,
                Some(candidate) = receiver_candidates.recv() => add_candidate(receiver, candidate).await?,
                _ = tokio::time::sleep(Duration::from_millis(20)) => {},
            }
        }
    })
    .await
    .map_err(|_| "local speaker test connection timed out".to_owned())??;
    if control.is_stopped() {
        return Ok(());
    }
    tokio::time::timeout(Duration::from_secs(2), tracks_rx.recv())
        .await
        .map_err(|_| "local speaker test track timed out".to_owned())?
        .ok_or_else(|| "local speaker test track ended".to_owned())?;
    output.set_adm_playout_enabled(true);
    let mut tick = tokio::time::interval(Duration::from_millis(10));
    for chunk in pcm.chunks(FRAME).cycle() {
        tick.tick().await;
        if control.is_stopped() {
            source.clear_buffer();
            return Ok(());
        }
        let volume = perceptual_output_gain(control.volume_percent.load(Ordering::Acquire));
        let data: Vec<_> = chunk
            .iter()
            .map(|value| {
                (f32::from(*value) * volume).clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
            })
            .chain(std::iter::repeat(0))
            .take(FRAME)
            .collect();
        source
            .capture_frame(&AudioFrame {
                data: data.into(),
                sample_rate: RATE,
                num_channels: 1,
                samples_per_channel: FRAME as u32,
            })
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

async fn add_candidate(
    peer: &PeerConnection,
    candidate: libwebrtc::ice_candidate::IceCandidate,
) -> Result<(), String> {
    peer.add_ice_candidate(candidate)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn speaker_test_loops_its_sound_at_live_volume_until_stopped() {
        // Synthetic ADMs: the decoded receiver track is what the chosen
        // output's ADM would mix, observed here through a WebRTC sink.
        let output = PeerConnectionFactory::loopback_only();
        let input = PeerConnectionFactory::loopback_only();
        let mut config = RtcConfiguration::default();
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        let sender = input.create_peer_connection(config.clone()).unwrap();
        let receiver = output.create_peer_connection(config).unwrap();
        let control = SpeakerTestControl::new(100);
        let pcm: Vec<i16> = (0..FRAME * 5)
            .map(|n| (1_000.0 * (std::f64::consts::TAU * n as f64 / 48.0).sin()) as i16)
            .collect();
        let task = {
            let (control, output, input, sender, receiver) = (
                control.clone(),
                output.clone(),
                input.clone(),
                sender.clone(),
                receiver.clone(),
            );
            tokio::spawn(async move {
                speaker_stream(&control, &output, &input, &sender, &receiver, &pcm).await
            })
        };
        let track = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(MediaStreamTrack::Audio(track)) = receiver
                    .transceivers()
                    .first()
                    .and_then(|transceiver| transceiver.receiver().track())
                {
                    break track;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        let mut decoded = NativeAudioStream::new(track, RATE as i32, 1);
        let mut peak = async |frames: usize| {
            let mut peak = 0;
            for _ in 0..frames {
                let frame = tokio::time::timeout(Duration::from_secs(2), decoded.next_frame())
                    .await
                    .unwrap()
                    .unwrap();
                peak = frame
                    .data
                    .iter()
                    .map(|value| value.unsigned_abs())
                    .fold(peak, u16::max);
            }
            peak
        };
        // Skip startup and jitter-buffer warmup, then read beyond one loop.
        peak(40).await;
        let normal = peak(20).await;
        assert!(
            normal > 700,
            "the looped sound must reach the output: {normal}"
        );
        control.set_volume(200);
        peak(30).await;
        let loud = peak(20).await;
        assert!(loud > normal * 3 / 2, "speaker volume applies live: {loud}");
        control.set_volume(0);
        peak(30).await;
        assert!(peak(20).await < 50, "0% is silent");
        control.stop();
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .expect("stop ends the loop promptly")
            .unwrap()
            .unwrap();
        sender.close();
        receiver.close();
    }

    #[test]
    fn late_processed_frame_cannot_cross_mute_reopen_or_cancel_epoch() {
        use std::sync::Barrier;

        let control = MicTestControl::new();
        let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
        {
            let mut devices = control.devices.lock().unwrap();
            control.change_live_gate(&mut devices, true);
            devices.bound_epoch = Some(devices.capture_epoch);
        }
        let old_epoch = control.live_epoch().unwrap();
        let ready = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let worker = {
            let (control, source, ready, release) = (
                control.clone(),
                source.clone(),
                ready.clone(),
                release.clone(),
            );
            std::thread::spawn(move || {
                // Captured under epoch 1; processing remains blocked while the
                // UI synchronously mutes and reopens the same microphone.
                ready.wait();
                release.wait();
                let frame = AudioFrame {
                    data: vec![7300; FRAME].into(),
                    sample_rate: RATE,
                    num_channels: 1,
                    samples_per_channel: FRAME as u32,
                };
                control
                    .publish_if_current(&source, &frame, old_epoch)
                    .unwrap()
            })
        };
        ready.wait();
        {
            let mut devices = control.devices.lock().unwrap();
            control.change_live_gate(&mut devices, false);
            control.change_live_gate(&mut devices, true);
            devices.bound_epoch = Some(devices.capture_epoch);
        }
        release.wait();
        assert!(
            !worker.join().unwrap(),
            "old PCM must not publish after reopen"
        );
        let fresh_epoch = control.live_epoch().unwrap();
        let fresh = AudioFrame {
            data: vec![2900; FRAME].into(),
            sample_rate: RATE,
            num_channels: 1,
            samples_per_channel: FRAME as u32,
        };
        assert!(
            control
                .publish_if_current(&source, &fresh, fresh_epoch)
                .unwrap()
        );
        control.cancel();
        assert!(
            !control
                .publish_if_current(&source, &fresh, fresh_epoch)
                .unwrap()
        );
    }

    #[test]
    fn zero_gain_fences_inflight_old_gain_and_positive_gain_waits_for_new_peer() {
        use super::super::JoinControl;
        use std::sync::Barrier;

        let route = JoinControl::new();
        let control = MicTestControl::new();
        control.require_fresh_on_reopen().unwrap();
        *route.capture.lock().unwrap() = Some(control.clone());
        {
            let mut devices = control.devices.lock().unwrap();
            control.change_live_gate(&mut devices, true);
            devices.bound_epoch = Some(devices.capture_epoch);
            devices.previously_live = true;
        }
        route.set_input_processing(175, 30).unwrap();
        let old_epoch = control.live_epoch().unwrap();
        let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
        let old_frame = AudioFrame {
            data: vec![8_100; FRAME].into(),
            sample_rate: RATE,
            num_channels: 1,
            samples_per_channel: FRAME as u32,
        };
        let ready = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let delayed = {
            let (control, source, ready, release) = (
                control.clone(),
                source.clone(),
                ready.clone(),
                release.clone(),
            );
            std::thread::spawn(move || {
                ready.wait();
                release.wait();
                control
                    .publish_if_current(&source, &old_frame, old_epoch)
                    .unwrap()
            })
        };
        ready.wait();
        route.set_input_processing(0, 30).unwrap();
        assert_eq!(control.live_epoch(), None);
        route.set_input_processing(125, 30).unwrap();
        control.set_live_recording(true).unwrap();
        assert_eq!(
            control.live_epoch(),
            None,
            "positive gain cannot reopen the old peer"
        );
        release.wait();
        assert!(
            !delayed.join().unwrap(),
            "old high-gain PCM crossed zero→positive"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires isolated private PulseAudio null input and output"]
    async fn delayed_old_decoder_source_cannot_enter_reopened_capture_peer() {
        assert_eq!(
            std::env::var("PULSE_SERVER").unwrap(),
            "unix:/tmp/caper-voice-silent-parity/native"
        );
        let control = MicTestControl::new();
        let mut test = MicTest::start(control.clone(), None, None).await.unwrap();
        control.require_fresh_on_reopen().unwrap();
        let old_factory = control.devices.lock().unwrap().input.clone().unwrap();
        let old_source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
        let old_track =
            old_factory.create_audio_track("private-old-generation", old_source.clone());
        test.sender.set_track(Some(old_track.into())).unwrap();
        control.set_live_recording(true).unwrap();
        let old_epoch = control.live_epoch().unwrap();
        let old_frame = AudioFrame {
            data: vec![7_300; FRAME].into(),
            sample_rate: RATE,
            num_channels: 1,
            samples_per_channel: FRAME as u32,
        };
        for _ in 0..35 {
            old_source.capture_frame_direct(&old_frame).unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let frame = test.next_live_frame().await.unwrap();
                if frame.data.iter().any(|value| *value > 1_000) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        // Leave old PCM queued in the decoder, then reopen without reading it.
        for _ in 0..12 {
            old_source.capture_frame_direct(&old_frame).unwrap();
        }
        control.set_live_recording(false).unwrap();
        control.set_live_recording(true).unwrap();
        let requested = control.requested_epoch().unwrap();
        assert_ne!(requested, old_epoch);
        assert_eq!(control.live_epoch(), None);
        assert!(
            !control
                .publish_if_current(&old_source, &old_frame, old_epoch)
                .unwrap()
        );
        assert!(test.reconnect_live(requested, None).await.unwrap());
        // Delayed old-source PCM after the new receiver is bound must be
        // inaudible; the new source below must still produce decoded PCM.
        for _ in 0..25 {
            old_source.capture_frame_direct(&old_frame).unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        for _ in 0..8 {
            let Ok(Some(frame)) =
                tokio::time::timeout(Duration::from_millis(30), test.next_live_frame()).await
            else {
                continue; // silence suppression may emit no RTP at all
            };
            assert!(
                frame.data.iter().all(|value| value.unsigned_abs() < 500),
                "old decoder PCM reached the replacement receiver"
            );
        }
        let fresh_factory = control.devices.lock().unwrap().input.clone().unwrap();
        let fresh_source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
        let fresh_track =
            fresh_factory.create_audio_track("private-new-generation", fresh_source.clone());
        test.sender.set_track(Some(fresh_track.into())).unwrap();
        let fresh_frame = AudioFrame {
            data: vec![-5_100; FRAME].into(),
            sample_rate: RATE,
            num_channels: 1,
            samples_per_channel: FRAME as u32,
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                fresh_source.capture_frame_direct(&fresh_frame).unwrap();
                tokio::time::sleep(Duration::from_millis(10)).await;
                if let Ok(Some(frame)) =
                    tokio::time::timeout(Duration::from_millis(10), test.next_live_frame()).await
                    && frame.data.iter().any(|value| *value < -1_000)
                {
                    break;
                }
            }
        })
        .await
        .expect("fresh capture did not reach the new decoded track");
    }

    #[test]
    fn voice_messages_record_what_a_call_publishes_or_fall_back_to_gain() {
        let settings = InputProcessing {
            gain_percent: 150,
            strength: 25,
        };
        let speech: Vec<i16> = (0..FRAME * 12)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let voice = (t * std::f32::consts::TAU * 180.0).sin()
                    + (t * std::f32::consts::TAU * 1_100.0).sin() * 0.3;
                (voice * 7_000.0) as i16
            })
            .collect();
        // RNNoise stands in for DPDFNet-8: tests have no ONNX Runtime.
        let mut call = ProcessedVoice::rnnoise();
        let published: Vec<i16> = speech
            .chunks(FRAME)
            .flat_map(|frame| call.process(frame, settings).unwrap().1)
            .collect();
        let mut voice = ProcessedVoice::rnnoise();
        let mut recorded = Vec::new();
        // Frames of any length, padded to whole hops.
        for frame in speech.chunks(FRAME) {
            recorded.extend(process_voice_message(&mut voice, frame, settings).unwrap());
        }
        assert_eq!(recorded, published);
        let short = process_voice_message(&mut ProcessedVoice::rnnoise(), &speech[..100], settings);
        assert_eq!(short.unwrap().len(), 100);
        assert!(
            process_voice_message(
                &mut ProcessedVoice::rnnoise(),
                &speech[..FRAME],
                InputProcessing {
                    gain_percent: 201,
                    strength: 25,
                },
            )
            .is_err()
        );
        assert_eq!(
            unprocessed_voice_message(&[1_000, -1_000, 30_000, -30_000], settings),
            [1_500, -1_500, i16::MAX, i16::MIN]
        );
        assert_eq!(
            unprocessed_voice_message(&[1_000, -1_000], InputProcessing::default()),
            [1_000, -1_000]
        );
    }

    #[test]
    fn processing_zero_is_exact_and_enhanced_has_bounded_output() {
        let input = [0, 1_000, -5_000, 28_000, -32_000];
        let process = |gain_percent, strength| {
            VoiceProcessor::default().process(
                &input,
                InputProcessing {
                    gain_percent,
                    strength,
                },
            )
        };
        assert_eq!(process(100, 0), input);
        assert_eq!(process(175, 0), [0, 1750, -8750, 32767, -32768]);
        assert_eq!(process(0, 80), [0; 5]);
        let enhanced = process(100, 100);
        assert_ne!(enhanced, input);
        assert!(
            enhanced
                .iter()
                .all(|sample| sample.unsigned_abs() <= 29_220)
        );
    }

    /// A voice message records from its own private ADM while a call-style
    /// live capture of the same (virtual) microphone keeps delivering audio,
    /// before, during and after it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated private PulseAudio null input and output"]
    async fn private_virtual_microphone_records_a_voice_message_beside_a_live_capture() {
        assert_eq!(
            std::env::var("PULSE_SERVER").unwrap(),
            "unix:/tmp/caper-voice-silent-parity/native"
        );
        // Synthetic speech (WebRTC suppresses pure tones) into the null sink
        // whose monitor is the default source, for the whole test.
        let speech = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i",
                "flite=text=Caper private voice message verification with several syllables and a changing cadence on an isolated null device while the call keeps listening",
                "-t", "12", "-af", "apad", "-f", "s16le", "-ar", "48000", "-ac", "1", "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(speech.status.success());
        let tone = speech.stdout;
        let mut feeder = std::process::Command::new("pacat")
            .args([
                "--playback",
                "--device=caper_silent_sink",
                "--raw",
                "--rate=48000",
                "--channels=1",
                "--format=s16le",
            ])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut writer = feeder.stdin.take().unwrap();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = writer.write_all(&tone);
        });
        let live_control = MicTestControl::new();
        let mut live = MicTest::start(live_control.clone(), None, None)
            .await
            .unwrap();
        live_control.set_live_recording(true).unwrap();
        live.reset_live_stream();
        /// Frames with speech in them that the call's capture decodes.
        async fn live_loud(live: &mut MicTest, wait: Duration) -> usize {
            let deadline = Instant::now() + wait;
            let mut count = 0;
            while Instant::now() < deadline {
                match tokio::time::timeout(Duration::from_millis(200), live.next_live_frame()).await
                {
                    Ok(Some(frame)) => {
                        let data: &[i16] = frame.data.as_ref();
                        if data.iter().any(|sample| sample.unsigned_abs() > 300) {
                            count += 1;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {}
                }
            }
            count
        }
        let before = live_loud(&mut live, Duration::from_millis(2_000)).await;
        assert!(
            before > 0,
            "the call's capture hears the virtual microphone"
        );
        let voice_control = MicTestControl::new();
        let mut voice = MicTest::start(voice_control.clone(), None, None)
            .await
            .unwrap();
        let stop = voice_control.clone();
        let (recorded, during) = tokio::join!(
            voice.record_voice_message(Duration::from_secs(600), 100, 25),
            async {
                let during = live_loud(&mut live, Duration::from_millis(1_500)).await;
                stop.finish_recording();
                during
            }
        );
        let pcm = recorded.unwrap();
        voice.stop();
        drop(voice);
        assert!(
            pcm.len() >= RATE as usize,
            "about 1.5 s recorded: {}",
            pcm.len()
        );
        assert!(pcm.iter().any(|sample| sample.unsigned_abs() > 1_000));
        assert!(during > 0, "the call's capture kept hearing the microphone");
        assert!(live_control.live_epoch().is_some());
        let after = live_loud(&mut live, Duration::from_millis(800)).await;
        assert!(
            after > 0,
            "stopping the voice message left the call's capture open"
        );
        // A 10:00 limit is counted in samples, never more.
        let limited_control = MicTestControl::new();
        let mut limited = MicTest::start(limited_control.clone(), None, None)
            .await
            .unwrap();
        let pcm = limited
            .record_voice_message(Duration::from_millis(250), 100, 25)
            .await
            .unwrap();
        assert_eq!(pcm.len(), RATE as usize / 4);
        limited.stop();
        live.stop();
        let _ = feeder.kill();
        let _ = feeder.wait();
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires isolated private PulseAudio null input and output"]
    async fn private_virtual_microphone_capture_and_local_playback() {
        assert_eq!(
            std::env::var("PULSE_SERVER").unwrap(),
            "unix:/tmp/caper-voice-silent-parity/native"
        );
        let control = MicTestControl::new();
        let mut test = MicTest::start(control.clone(), None, None).await.unwrap();
        assert!(
            !control
                .devices
                .lock()
                .unwrap()
                .input
                .as_ref()
                .is_some_and(|i| i.adm_recording_enabled())
        );
        let stop = control.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            stop.finish_recording();
        });
        let (recorded, reset) = tokio::join!(test.record(25), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            control.select_default_input()
        });
        reset.unwrap();
        let sample = recorded.unwrap();
        assert!(sample.natural.len() >= RATE as usize / 10);
        assert_eq!(sample.enhanced.len(), sample.natural.len());
        assert_eq!(sample.sample_rate, RATE);
        assert!(
            !control
                .devices
                .lock()
                .unwrap()
                .input
                .as_ref()
                .is_some_and(|i| i.adm_recording_enabled())
        );
        let sink_inputs = || {
            std::process::Command::new("pactl")
                .args(["list", "short", "sink-inputs"])
                .output()
                .unwrap()
                .stdout
        };
        let queued = control.prepare_playback();
        control.stop_playback();
        test.play_prepared(false, 100, queued).await.unwrap();
        assert!(!control.devices.lock().unwrap().output_acquired);
        assert!(
            sink_inputs().is_empty(),
            "stopped queued play opened output"
        );
        let replay = control.prepare_playback();
        let (played, reset) = tokio::join!(test.play_prepared(false, 100, replay), async {
            tokio::time::sleep(Duration::from_millis(70)).await;
            control
                .devices
                .lock()
                .unwrap()
                .output
                .as_ref()
                .unwrap()
                .select_default_playout_device()
        });
        played.unwrap();
        assert!(reset, "in-call system-default output reset failed");
        assert!(
            sink_inputs().is_empty(),
            "private sink was not idle after playback"
        );
        // Exercise the output path with an intentionally synthetic fixture.
        // The private null sink cannot play to hardware. The second local
        // peer must decode nonzero playback PCM after the source swap.
        test.sample.as_mut().unwrap().enhanced = vec![8_000; FRAME * 30];
        let mut observed = NativeAudioStream::new(test.stream.track(), RATE as i32, 1);
        let (played, received, output_open) = tokio::join!(
            test.play(true, 100),
            async {
                tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        if observed
                            .next_frame()
                            .await
                            .unwrap()
                            .data
                            .iter()
                            .any(|value| *value != 0)
                        {
                            break true;
                        }
                    }
                })
                .await
                .unwrap_or(false)
            },
            async {
                tokio::time::sleep(Duration::from_millis(70)).await;
                !sink_inputs().is_empty()
            }
        );
        played.unwrap();
        assert!(
            received,
            "synthetic playback did not reach local output peer"
        );
        assert!(
            output_open,
            "virtual output sink was never opened for playback"
        );
        test.sample.as_mut().unwrap().enhanced = vec![8_000; FRAME * 100];
        let stop = control.clone();
        let (interrupted, replayed) = tokio::join!(test.play(true, 100), async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            stop.stop_playback();
            assert!(
                sink_inputs().is_empty(),
                "stop must close virtual output now"
            );
            assert!(!stop.stopped.load(Ordering::Acquire));
            assert!(stop.devices.lock().unwrap().sender.is_some());
            test.play(false, 100).await
        });
        assert!(interrupted.is_ok(), "stopped generation is benign");
        replayed.unwrap();
        assert_eq!(test.sample.as_ref().unwrap().enhanced.len(), FRAME * 100);
        test.play(true, 100).await.unwrap();
        let stop = control.clone();
        let (interrupted, ()) = tokio::join!(test.play(true, 100), async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            stop.cancel();
        });
        assert!(interrupted.is_err(), "stop must interrupt local playback");
        assert!(
            sink_inputs().is_empty(),
            "stop must close the virtual output"
        );
        assert!(test.play(true, 100).await.is_err());
    }

    #[test]
    fn failed_capture_setup_closes_gate_and_does_not_swallow_retry() {
        let control = MicTestControl::new();
        for _ in 0..2 {
            assert_eq!(
                control.set_live_recording(true),
                Err("local capture is not ready".into())
            );
            assert!(!control.live_recording_enabled());
            assert_eq!(control.requested_epoch(), None);
            assert_eq!(control.live_epoch(), None);
            let devices = control.devices.lock().unwrap();
            assert!(
                !devices
                    .input
                    .as_ref()
                    .is_some_and(|i| i.adm_recording_enabled())
            );
            assert!(!devices.previously_live);
        }
    }

    #[test]
    fn failed_capture_rebind_retires_the_requested_epoch() {
        let control = MicTestControl::new();
        {
            let mut devices = control.devices.lock().unwrap();
            control.change_live_gate(&mut devices, true);
        }
        let epoch = control.requested_epoch().unwrap();
        assert_eq!(
            control.bind_capture(epoch),
            Err("local capture is not ready".into())
        );
        assert!(!control.live_recording_enabled());
        assert_eq!(control.requested_epoch(), None);
        assert_eq!(control.live_epoch(), None);
        assert!(!control.bind_capture(epoch).unwrap());
    }

    #[test]
    fn failed_input_switch_restores_live_intent_without_reopening_old_capture() {
        use super::super::{JoinControl, LocalAudio};

        for live in [false, true] {
            let capture = MicTestControl::new();
            capture.require_fresh_on_reopen().unwrap();
            {
                let mut devices = capture.devices.lock().unwrap();
                capture.change_live_gate(&mut devices, live);
                devices.previously_live = live;
                devices.bound_epoch = live.then_some(devices.capture_epoch);
            }
            let old_epoch = capture.live_epoch();
            let factory = PeerConnectionFactory::default();
            let peer = factory
                .create_peer_connection(RtcConfiguration::default())
                .unwrap();
            // Synthetic tracks only: no platform ADM, ICE gathering or mic.
            let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
            let microphone = factory.create_audio_track("route-rollback-fixture", source.clone());
            microphone.set_enabled(live);
            let transceiver = peer
                .add_transceiver(
                    microphone.clone().into(),
                    RtpTransceiverInit {
                        direction: RtpTransceiverDirection::SendOnly,
                        stream_ids: vec![],
                        send_encodings: vec![],
                    },
                )
                .unwrap();
            let silence = factory.create_audio_track("route-rollback-silence", source.clone());
            let (sending_silence, _) = tokio::sync::watch::channel(!live);
            let route = JoinControl::new();
            *route.capture.lock().unwrap() = Some(capture.clone());
            *route.local.lock().unwrap() = Some(LocalAudio {
                factory,
                peer,
                sender: transceiver.sender(),
                microphone: microphone.clone().into(),
                capture: capture.clone(),
                source,
                silence: silence.into(),
                on_microphone: live,
                sending_silence,
            });

            assert!(route.select_input("missing-route-fixture").is_err());
            assert!(
                !route.is_cancelled(),
                "the previous route is still available"
            );
            assert_eq!(capture.live_recording_enabled(), live);
            assert_eq!(capture.requested_epoch().is_some(), live);
            assert_eq!(capture.live_epoch(), None, "old capture must stay fenced");
            if live {
                assert_ne!(capture.requested_epoch(), old_epoch);
            }
            assert_eq!(microphone.enabled(), live);
            assert_eq!(route.device_intent.lock().unwrap().input, None);
            route.cancel();
        }
    }

    #[tokio::test]
    async fn stopped_before_setup_never_acquires_a_device() {
        let control = MicTestControl::new();
        control.cancel();
        assert!(MicTest::start(control, None, None).await.is_err());
    }

    #[test]
    fn cancelled_setup_cannot_publish_created_peers() {
        let control = MicTestControl::new();
        let (sender, receiver) = {
            let mut devices = control.devices.lock().unwrap();
            let (input, output) = devices.ensure_factories();
            (
                input
                    .create_peer_connection(RtcConfiguration::default())
                    .unwrap(),
                output
                    .create_peer_connection(RtcConfiguration::default())
                    .unwrap(),
            )
        };
        control.cancel();
        assert!(control.register_peers(&sender, &receiver).is_err());
        let devices = control.devices.lock().unwrap();
        assert!(devices.sender.is_none() && devices.receiver.is_none());
        assert_eq!(sender.connection_state(), PeerConnectionState::Closed);
        assert_eq!(receiver.connection_state(), PeerConnectionState::Closed);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires isolated private PulseAudio null input and output"]
    async fn stop_during_local_setup_does_not_activate_capture() {
        assert_eq!(
            std::env::var("PULSE_SERVER").unwrap(),
            "unix:/tmp/caper-voice-silent-parity/native"
        );
        let control = MicTestControl::new();
        let worker = tokio::spawn(MicTest::start(control.clone(), None, None));
        tokio::time::timeout(Duration::from_secs(2), async {
            while control.devices.lock().unwrap().sender.is_none() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
        control.cancel();
        assert!(
            tokio::time::timeout(Duration::from_secs(2), worker)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
        assert!(control.devices.lock().unwrap().released);
    }

    #[test]
    fn contour_fast_path_matches_full_processing_and_reset_is_deterministic() {
        let raw: Vec<i16> = (0..(FRAME * 5 + 137))
            .map(|i| {
                let t = i as f32 / RATE as f32;
                ((t * 440.0 * std::f32::consts::TAU).sin() * 14_000.0) as i16
            })
            .collect();
        let (clean, enhanced_a) = process_sample(&raw, 100, 65).unwrap();
        let enhanced_fast = contour_for_gain(&clean, 100, 65);
        assert_eq!(enhanced_a, enhanced_fast);
        // Changing enhancement strength must alter non-silent input on the contour fast path
        // (independent of whether DPDFNet-8 suppresses a pure sine tone to silence).
        let contour_low = contour_for_gain(&raw, 100, 20);
        let contour_high = contour_for_gain(&raw, 100, 95);
        assert_ne!(contour_low, contour_high);

        // Reusing one processor via `reset()` must yield identical output.
        let mut proc = ProcessedVoice::rnnoise();
        let (nat1, enh1) = process_sample_with(&mut proc, &raw, 120, 40).unwrap();
        proc.reset();
        let (nat2, enh2) = process_sample_with(&mut proc, &raw, 120, 40).unwrap();
        assert_eq!(nat1, nat2);
        assert_eq!(enh1, enh2);
    }

    #[test]
    fn output_volume_curve_is_gradual_below_unity_and_linear_above() {
        assert_eq!(perceptual_output_gain(0), 0.0);
        assert!((perceptual_output_gain(20) - 0.04).abs() < 1e-6);
        assert!((perceptual_output_gain(50) - 0.25).abs() < 1e-6);
        assert!((perceptual_output_gain(100) - 1.0).abs() < 1e-6);
        assert!((perceptual_output_gain(150) - 1.5).abs() < 1e-6);
        assert!((perceptual_output_gain(200) - 2.0).abs() < 1e-6);
        assert!((perceptual_output_gain(350) - 2.0).abs() < 1e-6);
    }
}
