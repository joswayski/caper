//! The caper-rtc voice engine: the same Caper call contract as
//! [`NativeSession`], on caper-rtc's transport, Opus, jitter buffer and voice
//! processing instead of libwebrtc. Chosen per join by the desktop's
//! "Use Caper’s own voice engine" setting (off by default).
//!
//! Voice only for now: it offers no screen sharing (the join's share settings
//! are withheld, so the call card hides Share), plays and records through the
//! system default devices, and watches no shares.

use super::input_processing::ProcessedVoice;
use super::{
    AudioDevices, AudioIntent, Diagnostics, IceServer, JoinControl, JoinResponse, JoinTiming,
    LoudnessWindow, MediaApi, MediaError, NativeSession, PendingRestart, Sdp, ShareSettings,
    SignalingResponse, Snapshot, TurnGeneration, TurnResponse, VoiceError, detached_leave,
    wanted_tracks,
};
use caper_rtc::audio::{FRAME, ProcessingSettings, VoiceEncoder, VoiceProcessing, audio_level};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{self, Peer, PeerConfig, PeerEvent};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};

/// libwebrtc's `disconnected` grace before a call counts as failed.
const DISCONNECTED_GRACE: Duration = Duration::from_secs(10);
/// Decoded audio kept ahead of the speakers.
const PLAYOUT_AHEAD: usize = 3 * FRAME;
/// The longest the media thread waits for its devices.
const DEVICE_WAIT: Duration = Duration::from_millis(10);
/// Rough speaker-to-microphone delay for echo cancellation: what we keep
/// ahead plus typical device buffers. AEC3 searches around it.
const ECHO_DELAY_MS: i32 = 70;

fn rtc_ice_servers(servers: &[IceServer]) -> Vec<peer::IceServer> {
    servers
        .iter()
        .map(|server| peer::IceServer {
            urls: match &server.urls {
                Value::String(url) => vec![url.clone()],
                Value::Array(urls) => urls
                    .iter()
                    .filter_map(|url| url.as_str().map(str::to_owned))
                    .collect(),
                _ => Vec::new(),
            },
            username: server.username.clone(),
            credential: server.credential.clone(),
        })
        .collect()
}

fn pairs(devices: &[super::AudioDevice]) -> Vec<(String, String)> {
    devices
        .iter()
        .map(|device| (device.id.clone(), device.name.clone()))
        .collect()
}

/// What the session and its media thread share.
struct Shared {
    peer: Peer,
    microphone: Mid,
    /// Pulled MIDs and the Caper track each carries.
    pulled: Mutex<HashMap<Mid, String>>,
    failed: AtomicBool,
}

pub struct RtcSession {
    api: MediaApi,
    control: JoinControl,
    shared: Arc<Shared>,
    media: Option<std::thread::JoinHandle<()>>,
    token: String,
    self_id: String,
    devices: AudioDevices,
    state_sequence: u64,
    audio_intent: AudioIntent,
    turn: Option<TurnGeneration>,
    restart_sequence: u64,
    pending_restart: Option<PendingRestart>,
    subscriptions: BTreeMap<String, Mid>,
    join_timing: Option<JoinTiming>,
    previous_stats: Option<(Instant, u64, u64)>,
}

fn install_crypto() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| str0m::crypto::from_feature_flags().install_process_default());
}

impl RtcSession {
    pub async fn join(
        api: MediaApi,
        name: &str,
        intent: AudioIntent,
        control: &JoinControl,
        join_started_at: Option<u64>,
    ) -> Result<Self, VoiceError> {
        tokio::select! {
            biased;
            () = control.cancelled() => Err(VoiceError::Local("voice join cancelled".into())),
            result = Self::join_inner(api, name, intent, control, join_started_at) => result,
        }
    }

    async fn join_inner(
        api: MediaApi,
        name: &str,
        intent: AudioIntent,
        control: &JoinControl,
        join_started_at: Option<u64>,
    ) -> Result<Self, VoiceError> {
        let joined: JoinResponse = api
            .post(
                "join",
                None,
                json!({"name":name,"muted":intent.muted,"deafened":intent.deafened,"joinStartedAt":join_started_at}),
            )
            .await
            .map_err(VoiceError::Media)?;
        control.issue(&joined.token);
        let token = joined.token.clone();
        match Self::connect(api.clone(), joined, intent, control).await {
            Ok(session) => Ok(session),
            Err(error) => {
                detached_leave(api, token);
                Err(error)
            }
        }
    }

    async fn connect(
        api: MediaApi,
        joined: JoinResponse,
        intent: AudioIntent,
        control: &JoinControl,
    ) -> Result<Self, VoiceError> {
        install_crypto();
        let servers = rtc_ice_servers(&joined.ice_servers);
        let (peer, offer, microphone) = tokio::task::spawn_blocking(move || {
            let peer = Peer::new(PeerConfig {
                ice_servers: servers,
                // Send-side estimation so Opus follows the link, starting
                // where libwebrtc does.
                bwe_start: Some(str0m::bwe::Bitrate::kbps(300)),
                ..PeerConfig::default()
            })
            .map_err(|error| error.to_string())?;
            peer.wait_gathered(Duration::from_secs(3));
            let (offer, mids) = peer.create_offer(&[(MediaKind::Audio, Direction::SendOnly)])?;
            Ok::<_, String>((peer, offer, mids[0]))
        })
        .await
        .map_err(|error| error.to_string())??;
        let events = peer.events();
        let response: SignalingResponse = api
            .post(
                "publish",
                Some(&joined.token),
                json!({"kind":"microphone","mid":microphone.to_string(),"sessionDescription":{"type":"offer","sdp":offer}}),
            )
            .await
            .map_err(VoiceError::Media)?;
        let answer = response
            .session_description
            .ok_or_else(|| "Couldn\u{2019}t connect to the call. Try again.".to_owned())?;
        peer.accept_answer(&answer.sdp)?;
        let published = Instant::now();
        let deadline = published + super::ICE_TIMEOUT;
        loop {
            match events.try_recv() {
                Ok(PeerEvent::Connected) => break,
                Ok(PeerEvent::Failed(_)) => {
                    return Err("Couldn\u{2019}t connect to the call. Try again.".into());
                }
                Ok(_) => continue,
                Err(_) if Instant::now() >= deadline => {
                    return Err("Couldn\u{2019}t connect to the call. Try again.".into());
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
        let connected = Instant::now();
        // Listed once: devices are not switched by this engine yet, and a
        // stable list keeps the call from mistaking it for an unplugged input.
        let devices = tokio::task::spawn_blocking(super::enumerate_audio_devices)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(AudioDevices {
                inputs: Vec::new(),
                outputs: Vec::new(),
            });
        let shared = Arc::new(Shared {
            peer,
            microphone,
            pulled: Mutex::new(HashMap::new()),
            failed: AtomicBool::new(false),
        });
        let media = {
            let (shared, control) = (shared.clone(), control.clone());
            std::thread::Builder::new()
                .name("caper-rtc-media".into())
                .spawn(move || run_media(&shared, &control, &events))
                .map_err(|error| error.to_string())?
        };
        Ok(Self {
            api,
            control: control.clone(),
            shared,
            media: Some(media),
            token: joined.token,
            self_id: joined.id,
            devices,
            state_sequence: 0,
            audio_intent: intent,
            turn: joined.turn,
            restart_sequence: 1,
            pending_restart: None,
            subscriptions: BTreeMap::new(),
            join_timing: Some(JoinTiming {
                published,
                connected,
                ice_connected: Some(connected),
            }),
            previous_stats: None,
        })
    }

    pub fn input_devices(&self) -> Vec<(String, String)> {
        pairs(&self.devices.inputs)
    }

    pub fn output_devices(&self) -> Vec<(String, String)> {
        pairs(&self.devices.outputs)
    }

    pub fn media_token(&self) -> &str {
        &self.token
    }

    pub fn self_id(&self) -> &str {
        &self.self_id
    }

    pub fn join_timing(&self) -> Option<JoinTiming> {
        self.join_timing
    }

    pub fn transport_failed(&self) -> bool {
        self.shared.failed.load(Ordering::Acquire)
    }

    pub fn turn_refresh_delay(&self) -> Option<Duration> {
        self.turn
            .as_ref()
            .map(|turn| Duration::from_millis(turn.refresh_after_ms.max(1_000)))
    }

    fn fail_closed(&mut self, error: MediaError) -> VoiceError {
        if !error.retryable() && !self.token.is_empty() {
            self.control.cancel();
            detached_leave(self.api.clone(), std::mem::take(&mut self.token));
        }
        VoiceError::Media(error)
    }

    async fn sync_state(&mut self) -> Result<(), VoiceError> {
        self.state_sequence += 1;
        let body = json!({
            "muted":self.audio_intent.muted,
            "deafened":self.audio_intent.deafened,
            "sequence":self.state_sequence
        });
        let result = self.api.post_empty("state", &self.token, body).await;
        result.map_err(|error| self.fail_closed(error))
    }

    pub async fn set_muted(&mut self, muted: bool) -> Result<(), VoiceError> {
        self.audio_intent.set_muted(muted);
        self.control.enforce_local_audio()?;
        self.sync_state().await
    }

    pub async fn set_deafened(&mut self, deafened: bool) -> Result<(), VoiceError> {
        if deafened == self.audio_intent.deafened {
            return Ok(());
        }
        self.audio_intent.set_deafened(deafened);
        self.control.enforce_local_audio()?;
        self.sync_state().await
    }

    /// Fresh TURN credentials; a new generation restarts ICE onto them.
    /// The restart offer is kept and replayed byte for byte until answered,
    /// as the libwebrtc engine does.
    pub async fn renew_turn(&mut self) -> Result<Duration, VoiceError> {
        if self.pending_restart.is_none() {
            let current = self
                .turn
                .as_ref()
                .ok_or_else(|| "Couldn\u{2019}t reconnect the call.".to_owned())?
                .generation
                .clone();
            let renewed = self
                .api
                .post("turn", Some(&self.token), json!({"generation":current}))
                .await;
            let credentials: TurnResponse = renewed.map_err(|error| self.fail_closed(error))?;
            if credentials.turn.generation == current {
                let delay = Duration::from_millis(credentials.turn.refresh_after_ms.max(1_000));
                self.turn = Some(credentials.turn);
                return Ok(delay);
            }
            let shared = self.shared.clone();
            let servers = rtc_ice_servers(&credentials.ice_servers);
            let offer = tokio::task::spawn_blocking(move || shared.peer.restart_ice(&servers))
                .await
                .map_err(|error| error.to_string())??;
            self.pending_restart = Some(PendingRestart {
                generation: credentials.turn,
                sequence: self.restart_sequence,
                offer: Sdp {
                    kind: "offer".into(),
                    sdp: offer,
                },
                answer_applied: false,
            });
        }
        let pending = self.pending_restart.as_ref().unwrap();
        if !pending.answer_applied {
            let response = pending.offer(&self.api, &self.token).await;
            let response = response.map_err(|error| self.fail_closed(error))?;
            let answer = response
                .session_description
                .ok_or_else(|| "Couldn\u{2019}t reconnect the call.".to_owned())?;
            self.shared.peer.accept_answer(&answer.sdp)?;
            self.pending_restart.as_mut().unwrap().answer_applied = true;
        }
        let acked = self
            .pending_restart
            .as_ref()
            .unwrap()
            .ack(&self.api, &self.token)
            .await;
        acked.map_err(|error| self.fail_closed(error))?;
        let generation = self.pending_restart.take().unwrap().generation;
        self.restart_sequence += 1;
        let delay = Duration::from_millis(generation.refresh_after_ms.max(1_000));
        self.turn = Some(generation);
        Ok(delay)
    }

    /// Renews the lease and pulls every microphone in the call.
    pub async fn snapshot(&mut self) -> Result<Snapshot, VoiceError> {
        let snapshot = self
            .api
            .post("snapshot", Some(&self.token), json!({}))
            .await;
        let snapshot: Snapshot = snapshot.map_err(|error| self.fail_closed(error))?;
        self.control.reconcile_participants(&snapshot)?;
        let wanted = wanted_tracks(&snapshot, &self.self_id, &BTreeSet::new());
        let stale: Vec<String> = self
            .subscriptions
            .keys()
            .filter(|track| !wanted.contains(*track))
            .cloned()
            .collect();
        for track in stale {
            if let Err(error) = self.unsubscribe(&track).await
                && error.terminal()
            {
                return Err(error);
            }
        }
        for track in wanted {
            if !self.subscriptions.contains_key(&track)
                && let Err(error) = self.subscribe(&track).await
                && error.terminal()
            {
                return Err(error);
            }
        }
        Ok(snapshot)
    }

    async fn subscribe(&mut self, track_id: &str) -> Result<(), VoiceError> {
        let response = self
            .api
            .post("subscribe", Some(&self.token), json!({"trackId":track_id}))
            .await;
        let response: SignalingResponse = match response {
            Ok(response) => response,
            Err(error)
                if error.status == Some(404) && error.code.as_deref() == Some("track_gone") =>
            {
                return Ok(());
            }
            // Another negotiation is pending; the next poll tries again.
            Err(error) if error.status == Some(409) => return Ok(()),
            Err(error) => return Err(self.fail_closed(error)),
        };
        let mid = response
            .tracks
            .first()
            .map(|track| Mid::from(track.mid.as_str()))
            .ok_or_else(|| "Couldn\u{2019}t connect to the call. Try again.".to_owned())?;
        self.subscriptions.insert(track_id.into(), mid);
        if let Ok(mut pulled) = self.shared.pulled.lock() {
            pulled.insert(mid, track_id.into());
        }
        let Some(offer) = response.session_description else {
            if response.requires_immediate_renegotiation {
                return Err("Couldn\u{2019}t connect to the call. Try again.".into());
            }
            return Ok(());
        };
        let answer = self.shared.peer.accept_offer(&offer.sdp)?;
        let negotiated = self
            .api
            .post_empty(
                "negotiate",
                &self.token,
                json!({"sessionDescription":{"type":"answer","sdp":answer}}),
            )
            .await;
        if let Err(error) = negotiated {
            if error.retryable() || error.status == Some(409) {
                // Forget the pull so the next poll subscribes it again.
                self.forget(track_id);
                if error.status == Some(409) {
                    return Ok(());
                }
            }
            return Err(self.fail_closed(error));
        }
        Ok(())
    }

    fn forget(&mut self, track_id: &str) {
        if let Some(mid) = self.subscriptions.remove(track_id)
            && let Ok(mut pulled) = self.shared.pulled.lock()
        {
            pulled.remove(&mid);
        }
    }

    async fn unsubscribe(&mut self, track_id: &str) -> Result<(), VoiceError> {
        let Some(mid) = self.subscriptions.get(track_id).copied() else {
            return Ok(());
        };
        self.forget(track_id);
        let closed = self
            .api
            .post_empty("close", &self.token, json!({"mid":mid.to_string()}))
            .await;
        match closed {
            // The server already closed pulls of a participant who left.
            Ok(()) => Ok(()),
            Err(error) if error.status == Some(404) => Ok(()),
            Err(error) => Err(self.fail_closed(error)),
        }
    }

    pub async fn diagnostics(&mut self) -> Result<Diagnostics, VoiceError> {
        let stats = self.shared.peer.stats();
        let now = Instant::now();
        let (receive_bitrate, send_bitrate) = match self.previous_stats {
            Some((at, rx, tx)) => {
                let seconds = now.duration_since(at).as_secs_f64().max(0.001);
                (
                    stats.bytes_rx.saturating_sub(rx) as f64 * 8.0 / seconds,
                    stats.bytes_tx.saturating_sub(tx) as f64 * 8.0 / seconds,
                )
            }
            None => (0.0, 0.0),
        };
        self.previous_stats = Some((now, stats.bytes_rx, stats.bytes_tx));
        Ok(Diagnostics {
            received_bytes: stats.bytes_rx,
            sent_bytes: stats.bytes_tx,
            receive_bitrate,
            send_bitrate,
            packets_lost: 0,
            max_jitter_ms: 0.0,
            round_trip_ms: stats.rtt.map_or(0.0, |rtt| rtt.as_secs_f64() * 1_000.0),
            route: if stats.relayed { "relay" } else { "direct" },
            checks: None,
        })
    }

    pub fn leave(mut self) {
        self.close();
    }

    fn close(&mut self) {
        self.control.cancel();
        if let Some(media) = self.media.take() {
            let _ = media.join();
        }
        if !self.token.is_empty() {
            detached_leave(self.api.clone(), std::mem::take(&mut self.token));
        }
    }
}

impl Drop for RtcSession {
    fn drop(&mut self) {
        self.close();
    }
}

/// Opens the default input and output at 48 kHz. Their callbacks only move
/// samples through the rings; everything else runs on the media thread.
/// The devices' callbacks ring `doorbell` when the media thread has work:
/// a whole frame of microphone audio, or the speakers about to run dry.
fn open_devices(
    capture: Arc<Mutex<VecDeque<i16>>>,
    playout: Arc<Mutex<VecDeque<i16>>>,
    doorbell: &SyncSender<()>,
) -> (Option<cpal::Stream>, Option<cpal::Stream>) {
    let host = cpal::default_host();
    let config = |device: &cpal::Device, input: bool| {
        let channels = if input {
            device.default_input_config().map(|c| c.channels())
        } else {
            device.default_output_config().map(|c| c.channels())
        };
        cpal::StreamConfig {
            channels: channels.unwrap_or(1).max(1),
            sample_rate: cpal::SampleRate(48_000),
            buffer_size: cpal::BufferSize::Default,
        }
    };
    let bell = doorbell.clone();
    let input = host.default_input_device().and_then(|device| {
        let config = config(&device, true);
        let channels = usize::from(config.channels);
        let stream = device
            .build_input_stream(
                &config,
                move |data: &[f32], _| {
                    if let Ok(mut ring) = capture.lock() {
                        // The first channel; drop audio the media thread fell behind on.
                        ring.extend(data.iter().step_by(channels).map(|s| (s * 32_767.0) as i16));
                        let excess = ring.len().saturating_sub(48_000 / 5);
                        ring.drain(..excess);
                        if ring.len() >= FRAME {
                            let _ = bell.try_send(());
                        }
                    }
                },
                |_| {},
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(stream)
    });
    let bell = doorbell.clone();
    let output = host.default_output_device().and_then(|device| {
        let config = config(&device, false);
        let channels = usize::from(config.channels);
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let mut ring = playout.lock().ok();
                    for frame in data.chunks_mut(channels) {
                        let sample = ring.as_mut().and_then(|r| r.pop_front()).unwrap_or(0);
                        frame.fill(f32::from(sample) / 32_768.0);
                    }
                    if ring.is_some_and(|r| r.len() < FRAME) {
                        let _ = bell.try_send(());
                    }
                },
                |_| {},
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(stream)
    });
    (input, output)
}

/// Microphone to network and network to speakers, until the call ends.
fn run_media(shared: &Shared, control: &JoinControl, events: &Receiver<PeerEvent>) {
    let capture = Arc::new(Mutex::new(VecDeque::<i16>::new()));
    let playout = Arc::new(Mutex::new(VecDeque::<i16>::new()));
    let (doorbell, rung) = sync_channel(1);
    let (input, _output) = open_devices(capture.clone(), playout.clone(), &doorbell);
    if input.is_none() {
        control.capture_failed.store(true, Ordering::Release);
    }
    let mut denoiser = ProcessedVoice::new();
    // AEC3 on the raw microphone, then DPDFNet (it replaces libwebrtc's
    // noise suppressor), then AGC2. Cancelling echo before denoising scored
    // 20.3 dB ERLE against 16.7 dB the other way round on AEC Challenge
    // clips, and better AECMOS echo and degradation scores.
    let mut processing = VoiceProcessing::new(ProcessingSettings {
        echo_cancellation: true,
        noise_suppression: false,
        gain_control: false,
    });
    processing.set_delay_ms(ECHO_DELAY_MS);
    let mut gain = VoiceProcessing::new(ProcessingSettings {
        echo_cancellation: false,
        noise_suppression: false,
        gain_control: true,
    });
    let Ok(mut encoder) = VoiceEncoder::new(32_000, false) else {
        shared.failed.store(true, Ordering::Release);
        return;
    };
    let pt = shared.peer.payload_type(shared.microphone, Codec::Opus);
    let mut rtp = 0u64;
    let mut buffers: HashMap<String, (JitterBuffer, LoudnessWindow)> = HashMap::new();
    let mut local_loudness = LoudnessWindow::default();
    let mut disconnected_since: Option<Instant> = None;
    let mut processed = vec![0i16; FRAME];
    let mut last_loss_report = Instant::now();
    while !control.is_cancelled() {
        // The receivers' reports tell the encoder how much loss to protect
        // against, and the round-trip time whether a queue is building.
        if last_loss_report.elapsed() >= Duration::from_secs(1) {
            last_loss_report = Instant::now();
            let stats = shared.peer.stats();
            if let Some(loss) = stats.egress_loss {
                encoder.report_loss(loss);
            }
            if let Some(rtt) = stats.report_rtt {
                encoder.report_rtt(rtt);
            }
        }
        while let Ok(event) = events.try_recv() {
            match event {
                PeerEvent::Bitrate(estimate) => encoder.link_bitrate(estimate.as_u64()),
                PeerEvent::Media(media) => {
                    let track = shared
                        .pulled
                        .lock()
                        .ok()
                        .and_then(|pulled| pulled.get(&media.mid).cloned());
                    if let Some(track) = track {
                        let entry = buffers.entry(track).or_insert_with(|| {
                            (
                                JitterBuffer::new(1).expect("Opus decoder"),
                                LoudnessWindow::default(),
                            )
                        });
                        entry.0.push(media.rtp_time, media.arrived, &media.data);
                    }
                }
                PeerEvent::Connected => disconnected_since = None,
                PeerEvent::Disconnected => {
                    disconnected_since.get_or_insert_with(Instant::now);
                }
                PeerEvent::Failed(_) => shared.failed.store(true, Ordering::Release),
                _ => {}
            }
        }
        if disconnected_since.is_some_and(|since| since.elapsed() > DISCONNECTED_GRACE) {
            shared.failed.store(true, Ordering::Release);
        }
        let active = control.activated.load(Ordering::Acquire) && !control.is_cancelled();
        let (muted, deafened) = control
            .audio
            .lock()
            .map(|audio| *audio)
            .unwrap_or((true, true));
        let settings = control
            .input_processing
            .lock()
            .map(|settings| *settings)
            .unwrap_or_default();
        let sending = active
            && !muted
            && settings.gain_percent > 0
            && !control.testing.load(Ordering::Acquire);

        loop {
            let mut frame: Vec<i16> = match capture.lock() {
                Ok(mut ring) if ring.len() >= FRAME => ring.drain(..FRAME).collect(),
                _ => break,
            };
            // Muted still sends silence, which keeps the published MID alive.
            if sending {
                processing.capture(&mut frame);
            }
            if sending
                && denoiser
                    .process_enhanced(&frame, settings, &mut processed)
                    .is_ok()
            {
                gain.capture(&mut processed);
                if local_loudness.push(&processed) == Some(true) {
                    control.record_loud(None);
                }
            } else {
                processed.fill(0);
            }
            let Ok(Some(packet)) = encoder.push(&processed) else {
                continue;
            };
            if let Some(pt) = pt {
                let time = MediaTime::new(rtp, Frequency::FORTY_EIGHT_KHZ);
                let level = audio_level(&processed);
                let voice = Some((-level, sending && level < 60));
                let _ = shared
                    .peer
                    .write(shared.microphone, pt, time, &packet, voice);
            }
            rtp += caper_rtc::audio::packet_samples(&packet).unwrap_or(960) as u64;
        }

        let pulled: BTreeSet<String> = shared
            .pulled
            .lock()
            .map(|pulled| pulled.values().cloned().collect())
            .unwrap_or_default();
        buffers.retain(|track, _| pulled.contains(track));
        loop {
            if playout
                .lock()
                .map_or(true, |ring| ring.len() >= PLAYOUT_AHEAD)
            {
                break;
            }
            let mut mixed = [0i32; FRAME];
            for (track, (buffer, loudness)) in &mut buffers {
                let pcm = buffer.pull();
                if loudness.push(&pcm) == Some(true) {
                    control.record_loud(Some(track));
                }
                let volume = control
                    .playback
                    .lock()
                    .map_or(0.0, |playback| playback.effective_volume(track));
                for (sum, sample) in mixed.iter_mut().zip(&pcm) {
                    *sum += (f64::from(*sample) * volume) as i32;
                }
            }
            let out: Vec<i16> = if active && !deafened {
                mixed
                    .iter()
                    .map(|s| (*s).clamp(-32_768, 32_767) as i16)
                    .collect()
            } else {
                vec![0; FRAME]
            };
            processing.render(&out);
            if let Ok(mut ring) = playout.lock() {
                ring.extend(out);
            }
        }
        // Woken by the devices; the timeout keeps playout and the network
        // going without a microphone.
        let _ = rung.recv_timeout(DEVICE_WAIT);
    }
    drop(input);
}

/// The call's engine: libwebrtc's, or caper-rtc behind the setting.
pub enum CallSession {
    Webrtc(NativeSession),
    Own(RtcSession),
}

macro_rules! each {
    ($self:ident, $session:ident => $body:expr) => {
        match $self {
            CallSession::Webrtc($session) => $body,
            CallSession::Own($session) => $body,
        }
    };
}

impl CallSession {
    #[allow(clippy::too_many_arguments)]
    pub async fn join(
        own_engine: bool,
        api: MediaApi,
        name: &str,
        intent: AudioIntent,
        input_guid: Option<&str>,
        output_guid: Option<&str>,
        control: &JoinControl,
        join_started_at: Option<u64>,
    ) -> Result<Self, VoiceError> {
        if own_engine {
            RtcSession::join(api, name, intent, control, join_started_at)
                .await
                .map(Self::Own)
        } else {
            let session = NativeSession::join(
                api,
                name,
                intent,
                input_guid,
                output_guid,
                control,
                join_started_at,
            );
            session.await.map(Self::Webrtc)
        }
    }

    pub fn input_devices(&self) -> Vec<(String, String)> {
        each!(self, s => s.input_devices())
    }
    pub fn output_devices(&self) -> Vec<(String, String)> {
        each!(self, s => s.output_devices())
    }
    pub fn media_token(&self) -> &str {
        each!(self, s => s.media_token())
    }
    pub fn self_id(&self) -> &str {
        each!(self, s => s.self_id())
    }
    pub fn join_timing(&self) -> Option<JoinTiming> {
        each!(self, s => s.join_timing())
    }
    pub fn transport_failed(&self) -> bool {
        each!(self, s => s.transport_failed())
    }
    pub fn turn_refresh_delay(&self) -> Option<Duration> {
        each!(self, s => s.turn_refresh_delay())
    }
    pub async fn set_muted(&mut self, muted: bool) -> Result<(), VoiceError> {
        each!(self, s => s.set_muted(muted).await)
    }
    pub async fn set_deafened(&mut self, deafened: bool) -> Result<(), VoiceError> {
        each!(self, s => s.set_deafened(deafened).await)
    }
    pub async fn renew_turn(&mut self) -> Result<Duration, VoiceError> {
        each!(self, s => s.renew_turn().await)
    }
    pub async fn snapshot(&mut self) -> Result<Snapshot, VoiceError> {
        each!(self, s => s.snapshot().await)
    }
    pub async fn diagnostics(&mut self) -> Result<Diagnostics, VoiceError> {
        each!(self, s => s.diagnostics().await)
    }
    pub fn leave(self) {
        each!(self, s => s.leave())
    }

    /// caper-rtc has no screen sharing yet: withholding the settings hides
    /// Share, and nothing is watched.
    pub fn share_settings(&self) -> Option<ShareSettings> {
        match self {
            Self::Webrtc(s) => s.share_settings(),
            Self::Own(_) => None,
        }
    }
    pub fn set_watching(&mut self, participant: &str, watching: bool) {
        if let Self::Webrtc(s) = self {
            s.set_watching(participant, watching);
        }
    }
    pub fn share_ended(&self) -> bool {
        matches!(self, Self::Webrtc(s) if s.share_ended())
    }
    pub async fn publish_share(
        &mut self,
        captured: super::CapturedShare,
    ) -> Result<bool, VoiceError> {
        match self {
            Self::Webrtc(s) => s.publish_share(captured).await,
            Self::Own(_) => Err(VoiceError::Local(
                "Screen sharing isn\u{2019}t available with this voice engine yet.".into(),
            )),
        }
    }
    pub async fn stop_share(&mut self) -> Result<(), VoiceError> {
        match self {
            Self::Webrtc(s) => s.stop_share().await,
            Self::Own(_) => Ok(()),
        }
    }
    pub async fn confirm_share(&mut self) -> Result<(), VoiceError> {
        match self {
            Self::Webrtc(s) => s.confirm_share().await,
            Self::Own(_) => Ok(()),
        }
    }
}
