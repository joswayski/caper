//! The caper-rtc voice engine: the same Caper call contract as
//! [`NativeSession`], on caper-rtc's transport, Opus, jitter buffer and voice
//! processing instead of libwebrtc. Chosen per join by the desktop's
//! "Use Caper’s own voice engine" setting (off by default).
//!
//! Screen shares go out as VP8 (libvpx) with computer sound as stereo Opus,
//! and watched shares decode from VP8 or H.264. Capture still uses
//! libwebrtc's desktop and loopback capturers. Plays and records through the
//! system default devices.

use super::input_processing::ProcessedVoice;
use super::screen_share::{AudioCapture, Capture, FrameSlot, ShareSource, VideoSink};
use super::{
    AudioDevices, AudioIntent, CapturedShare, Diagnostics, IceServer, JoinControl, JoinResponse,
    JoinTiming, LoudnessWindow, MediaApi, MediaError, NativeSession, PendingRestart, SCREEN,
    SCREEN_AUDIO, ScreenFrame, Sdp, ShareSettings, SignalingResponse, Snapshot, TurnGeneration,
    TurnResponse, VoiceError, confirm_share, detached_leave, refused_before_provider,
    start_capture, wanted_tracks,
};
use caper_rtc::audio::{
    FRAME, ProcessingSettings, SoundEncoder, VoiceEncoder, VoiceProcessing, audio_level,
};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{self, Media, Peer, PeerConfig, PeerEvent};
use caper_rtc::video::{ScreenDecoder, ScreenEncoder, is_keyframe};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};

/// libwebrtc's `disconnected` grace before a call counts as failed.
const DISCONNECTED_GRACE: Duration = Duration::from_secs(10);
/// Decoded audio kept ahead of the speakers, in stereo samples.
const PLAYOUT_AHEAD: usize = 3 * 2 * FRAME;
/// The longest the media thread waits for its devices.
const DEVICE_WAIT: Duration = Duration::from_millis(10);
/// Rough speaker-to-microphone delay for echo cancellation: what we keep
/// ahead plus typical device buffers. AEC3 searches around it.
const ECHO_DELAY_MS: i32 = 70;
/// Share of the bandwidth estimate a share's video may use; the rest
/// absorbs the estimate's error. Voice and computer sound come off first.
const VIDEO_SHARE_PERCENT: u64 = 85;
/// What the microphone and computer sound take with their headers.
const VOICE_BPS: u64 = 50_000;
const SOUND_BPS: u64 = 150_000;
/// A watched share's frames waiting for its decoder; more means it is
/// behind, and a keyframe gets it back.
const SCREEN_QUEUE: usize = 32;
/// The shortest time between keyframe requests for one share.
const KEYFRAME_REQUEST_GAP: Duration = Duration::from_millis(300);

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
    /// Congestion control's latest estimate, bits per second.
    estimate: AtomicU64,
    /// A viewer of our share asked for a keyframe.
    keyframe: AtomicBool,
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
    share_settings: Option<ShareSettings>,
    /// Participants whose screen share this call pulls.
    watching: BTreeSet<String>,
    share: Option<OwnShare>,
}

/// A screen being captured for caper-rtc, ready to publish.
pub struct OwnCapture {
    capture: Capture,
    frames: FrameSlot,
    sound: Option<(AudioCapture, Arc<Mutex<Option<SoundSender>>>)>,
}

/// Your share: its capture, its MIDs, and the thread encoding its video.
struct OwnShare {
    capture: Capture,
    sound: Option<AudioCapture>,
    mids: Vec<Mid>,
    stop: Arc<AtomicBool>,
    sender: Option<std::thread::JoinHandle<()>>,
}

impl Drop for OwnShare {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(sender) = self.sender.take() {
            let _ = sender.join();
        }
    }
}

/// Encodes computer sound in the loopback capturer's callback and sends it.
struct SoundSender {
    encoder: SoundEncoder,
    shared: Arc<Shared>,
    mid: Mid,
    pt: str0m::media::Pt,
    rtp: u64,
    stereo: Vec<i16>,
}

impl SoundSender {
    fn push(&mut self, samples: &[i16], rate: u32, channels: u32) {
        // The capturers deliver 48 kHz; anything else would play at the
        // wrong speed.
        if rate != 48_000 {
            return;
        }
        let channels = channels as usize;
        self.stereo.clear();
        for frame in samples.chunks_exact(channels) {
            let left = frame[0];
            self.stereo.extend([left, *frame.get(1).unwrap_or(&left)]);
        }
        let Ok(packets) = self.encoder.push(&self.stereo) else {
            return;
        };
        for packet in packets {
            let time = MediaTime::new(self.rtp, Frequency::FORTY_EIGHT_KHZ);
            let _ = self
                .shared
                .peer
                .write(self.mid, self.pt, time, &packet, None);
            self.rtp += caper_rtc::audio::PACKET as u64;
        }
    }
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
            estimate: AtomicU64::new(300_000),
            keyframe: AtomicBool::new(false),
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
            share_settings: joined.screen_share,
            watching: BTreeSet::new(),
            share: None,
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
        // A share that ended is not watched again when its sharer shares later.
        self.watching.retain(|id| {
            snapshot
                .participants
                .iter()
                .any(|participant| &participant.id == id && participant.sharing())
        });
        let wanted = wanted_tracks(&snapshot, &self.self_id, &self.watching);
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

    /// What the call shares at, from the join.
    pub fn share_settings(&self) -> Option<ShareSettings> {
        self.share_settings
    }

    /// Starts or stops pulling `participant`'s screen share (and its sound);
    /// the next snapshot does it.
    pub fn set_watching(&mut self, participant: &str, watching: bool) {
        if watching {
            self.watching.insert(participant.to_owned());
        } else {
            self.watching.remove(participant);
        }
    }

    /// Your share's screen or window went away, or the desktop stopped it.
    pub fn share_ended(&self) -> bool {
        self.share
            .as_ref()
            .is_some_and(|share| share.capture.ended())
    }

    /// Captures `source` at the call's cap for caper-rtc, returning once it
    /// has a first picture. None when the desktop's picker was dismissed.
    pub async fn capture_share(
        settings: ShareSettings,
        source: ShareSource,
        share_audio: bool,
        control: JoinControl,
    ) -> Result<Option<OwnCapture>, VoiceError> {
        // The sound waits here, unsent, until the share is published.
        let sound = share_audio
            .then(|| {
                let sink = Arc::new(Mutex::new(None::<SoundSender>));
                let callback = sink.clone();
                AudioCapture::start(&source, move |samples, rate, channels| {
                    if let Ok(mut sender) = callback.lock()
                        && let Some(sender) = sender.as_mut()
                    {
                        sender.push(samples, rate, channels);
                    }
                })
                .map(|capture| (capture, sink))
            })
            .flatten();
        let frames = FrameSlot::default();
        let sink = VideoSink::Frames(frames.clone());
        Ok(start_capture(settings, source, sink, &control)
            .await?
            .map(|capture| OwnCapture {
                capture,
                frames,
                sound,
            }))
    }

    /// Publishes a captured share: offers send-only video (and computer
    /// sound) on the call's connection and sends `share`. Returns whether the
    /// share carries sound. A share the API refuses rolls back and leaves
    /// the call as it was.
    pub async fn publish_share(&mut self, captured: OwnCapture) -> Result<bool, VoiceError> {
        let settings = self
            .share_settings
            .filter(|settings| settings.max_shares > 0)
            .ok_or("Screen sharing is turned off.")?;
        if let Some(share) = &self.share {
            return Ok(share.sound.is_some());
        }
        let failed = "Couldn\u{2019}t start screen sharing. Try again.";
        let has_sound = captured.sound.is_some();
        let mut media = vec![(MediaKind::Video, Direction::SendOnly)];
        if has_sound {
            media.push((MediaKind::Audio, Direction::SendOnly));
        }
        let (offer, mids) = match self.shared.peer.create_offer(&media) {
            Ok(offer) => offer,
            Err(detail) => {
                self.control.clear_own_screen();
                return Err(VoiceError::Local(detail));
            }
        };
        let mut body = json!({
            "mid": mids[0].to_string(),
            "sessionDescription": {"type":"offer","sdp":offer},
        });
        if has_sound {
            body["audioMid"] = json!(mids[1].to_string());
        }
        let response: SignalingResponse =
            match self.api.post("share", Some(&self.token), body).await {
                Ok(response) => response,
                Err(error) => {
                    self.shared.peer.rollback();
                    self.control.clear_own_screen();
                    if refused_before_provider(&error) {
                        return Err(VoiceError::Media(error));
                    }
                    return Err(self.fail_closed(error));
                }
            };
        let answered = response
            .session_description
            .ok_or_else(|| failed.to_owned())
            .and_then(|answer| self.shared.peer.accept_answer(&answer.sdp));
        // Clients on libwebrtc all decode VP8; an answer without it is an
        // SFU this engine can't share through.
        let video_pt = answered.and_then(|()| {
            self.shared
                .peer
                .payload_type(mids[0], Codec::Vp8)
                .ok_or_else(|| failed.to_owned())
        });
        let sound_pt = mids
            .get(1)
            .and_then(|mid| self.shared.peer.payload_type(*mid, Codec::Opus));
        let video_pt = match video_pt {
            Ok(pt) => pt,
            Err(detail) => {
                self.shared.peer.retire(&mids);
                self.control.clear_own_screen();
                let _ = self
                    .api
                    .post_empty("share-stop", &self.token, json!({}))
                    .await;
                return Err(VoiceError::Local(detail));
            }
        };
        let OwnCapture {
            capture,
            frames,
            sound,
        } = captured;
        let sound = match (sound, sound_pt) {
            (Some((capture, sink)), Some(pt)) => {
                let encoder = SoundEncoder::new()?;
                if let Ok(mut sink) = sink.lock() {
                    *sink = Some(SoundSender {
                        encoder,
                        shared: self.shared.clone(),
                        mid: mids[1],
                        pt,
                        rtp: 0,
                        stereo: Vec::new(),
                    });
                }
                Some(capture)
            }
            _ => None,
        };
        // Probe up to what the share may use, so its video sharpens as the
        // estimate grows instead of staying where voice left it.
        let cap_bps = u64::from(settings.max_bitrate_kbps) * 1_000;
        let wanted = cap_bps + VOICE_BPS + if sound.is_some() { SOUND_BPS } else { 0 };
        self.shared
            .peer
            .set_desired_bitrate(str0m::bwe::Bitrate::bps(wanted));
        let stop = Arc::new(AtomicBool::new(false));
        let sender = {
            let (shared, stop) = (self.shared.clone(), stop.clone());
            let (video_mid, sound) = (mids[0], sound.is_some());
            std::thread::Builder::new()
                .name("caper-rtc-share".into())
                .spawn(move || {
                    send_screen(
                        &shared, &frames, video_mid, video_pt, settings, sound, &stop,
                    );
                })
                .ok()
        };
        let has_sound = sound.is_some();
        self.share = Some(OwnShare {
            capture,
            sound,
            mids,
            stop,
            sender,
        });
        Ok(has_sound)
    }

    /// Stops your screen share (the server's too, even with nothing running
    /// here: a stop whose response was lost); the call and microphone carry
    /// on. A transient failure is left for the next roster to ask again.
    pub async fn stop_share(&mut self) -> Result<(), VoiceError> {
        if let Some(share) = self.share.take() {
            self.shared.peer.retire(&share.mids);
            self.shared
                .peer
                .set_desired_bitrate(str0m::bwe::Bitrate::ZERO);
        }
        self.control.clear_own_screen();
        match self
            .api
            .post_empty("share-stop", &self.token, json!({}))
            .await
        {
            Ok(()) => Ok(()),
            Err(error) if error.retryable() => Ok(()),
            Err(error) => Err(self.fail_closed(error)),
        }
    }

    /// Answers "Still sharing?": the share runs another check period.
    pub async fn confirm_share(&mut self) -> Result<(), VoiceError> {
        confirm_share(&self.api, &self.token).await
    }

    pub fn leave(mut self) {
        self.close();
    }

    fn close(&mut self) {
        self.share = None;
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
/// samples through the rings (mono in, interleaved stereo out); everything
/// else runs on the media thread.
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
                        let mut next = || {
                            let sample = ring.as_mut().and_then(|r| r.pop_front()).unwrap_or(0);
                            f32::from(sample) / 32_768.0
                        };
                        let (left, right) = (next(), next());
                        match frame {
                            [mono] => *mono = (left + right) / 2.0,
                            [l, r, rest @ ..] => {
                                (*l, *r) = (left, right);
                                rest.fill(0.0);
                            }
                            [] => {}
                        }
                    }
                    if ring.is_some_and(|r| r.len() < 2 * FRAME) {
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
    let mut screens: HashMap<String, ScreenView> = HashMap::new();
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
                PeerEvent::Bitrate(estimate) => {
                    shared.estimate.store(estimate.as_u64(), Ordering::Release);
                    encoder.link_bitrate(estimate.as_u64());
                }
                PeerEvent::KeyframeRequest(_) => shared.keyframe.store(true, Ordering::Release),
                PeerEvent::Media(media) => {
                    let track = shared
                        .pulled
                        .lock()
                        .ok()
                        .and_then(|pulled| pulled.get(&media.mid).cloned());
                    let Some(track) = track else {
                        continue;
                    };
                    if media.codec == Codec::Opus {
                        let stereo = control.track_kind(&track).as_deref() == Some(SCREEN_AUDIO);
                        let entry = buffers.entry(track).or_insert_with(|| {
                            (
                                JitterBuffer::new(if stereo { 2 } else { 1 })
                                    .expect("Opus decoder"),
                                LoudnessWindow::default(),
                            )
                        });
                        entry.0.push(media.rtp_time, media.arrived, &media.data);
                    } else if control.track_kind(&track).as_deref() == Some(SCREEN) {
                        screens
                            .entry(track)
                            .or_insert_with_key(|track| ScreenView::new(track, control))
                            .receive(shared, media);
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
        screens.retain(|track, _| pulled.contains(track));
        loop {
            if playout
                .lock()
                .map_or(true, |ring| ring.len() >= PLAYOUT_AHEAD)
            {
                break;
            }
            // Interleaved stereo: voices in both ears, computer sound as sent.
            let mut mixed = [0i32; 2 * FRAME];
            for (track, (buffer, loudness)) in &mut buffers {
                let pcm = buffer.pull();
                if loudness.push(&pcm) == Some(true) {
                    control.record_loud(Some(track));
                }
                let volume = control
                    .playback
                    .lock()
                    .map_or(0.0, |playback| playback.effective_volume(track));
                let gain = |sample: &i16| (f64::from(*sample) * volume) as i32;
                if pcm.len() == 2 * FRAME {
                    for (sum, sample) in mixed.iter_mut().zip(&pcm) {
                        *sum += gain(sample);
                    }
                } else {
                    for ([left, right], sample) in mixed.as_chunks_mut::<2>().0.iter_mut().zip(&pcm)
                    {
                        let sample = gain(sample);
                        *left += sample;
                        *right += sample;
                    }
                }
            }
            let audible = active && !deafened;
            let out: Vec<i16> = mixed
                .iter()
                .map(|s| {
                    if audible {
                        (*s).clamp(-32_768, 32_767) as i16
                    } else {
                        0
                    }
                })
                .collect();
            // Echo cancellation hears what the speakers play, as mono.
            let reference: Vec<i16> = out
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[left, right]| ((i32::from(*left) + i32::from(*right)) / 2) as i16)
                .collect();
            processing.render(&reference);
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

/// Encodes your share's frames as they come and sends them, at what the
/// bandwidth estimate leaves after voice and computer sound, up to the
/// call's cap.
fn send_screen(
    shared: &Shared,
    frames: &FrameSlot,
    mid: Mid,
    pt: str0m::media::Pt,
    settings: ShareSettings,
    sound: bool,
    stop: &AtomicBool,
) {
    let cap = u64::from(settings.max_bitrate_kbps) * 1_000;
    let budget = |estimate: u64| {
        let others = VOICE_BPS + if sound { SOUND_BPS } else { 0 };
        (estimate * VIDEO_SHARE_PERCENT / 100)
            .saturating_sub(others)
            .min(cap) as u32
    };
    let fps = settings.max_frame_rate.max(1) as f32;
    let start = budget(shared.estimate.load(Ordering::Acquire));
    let Ok(mut encoder) = ScreenEncoder::new(start, fps) else {
        return;
    };
    let mut first: Option<Instant> = None;
    while !stop.load(Ordering::Acquire) {
        let Some(frame) = frames.take(Duration::from_millis(200)) else {
            continue;
        };
        if shared.keyframe.swap(false, Ordering::AcqRel) {
            encoder.request_keyframe();
        }
        encoder.set_bitrate(budget(shared.estimate.load(Ordering::Acquire)));
        let unit = encoder.encode(&frame.data, frame.width, frame.height);
        let since = frame.captured - *first.get_or_insert(frame.captured);
        frames.recycle(frame.data);
        if let Ok(unit) = unit
            && !unit.is_empty()
        {
            let ticks = (since.as_micros() * 90 / 1_000) as u64;
            let time = MediaTime::new(ticks, Frequency::NINETY_KHZ);
            let _ = shared.peer.write(mid, pt, time, &unit, None);
        }
    }
}

/// A watched share: frames go to a decoder thread, which keeps the newest
/// picture in the call's screens for the viewer.
struct ScreenView {
    frames: Option<SyncSender<(Codec, Arc<[u8]>)>>,
    decoder: Option<std::thread::JoinHandle<()>>,
    /// Lost frames broke the picture: drop until a keyframe.
    waiting: bool,
    asked: Option<Instant>,
}

impl ScreenView {
    fn new(track: &str, control: &JoinControl) -> Self {
        let (frames, received) = sync_channel(SCREEN_QUEUE);
        let screens = control.screens.clone();
        let track = track.to_owned();
        let decoder = std::thread::Builder::new()
            .name("caper-rtc-screen".into())
            .spawn(move || decode_screen(&track, &received, &screens))
            .ok();
        Self {
            frames: Some(frames),
            decoder,
            waiting: true,
            asked: None,
        }
    }

    fn receive(&mut self, shared: &Shared, media: Media) {
        if !media.contiguous {
            self.waiting = true;
        }
        if self.waiting && is_keyframe(media.codec, &media.data) {
            self.waiting = false;
        }
        let delivered = !self.waiting
            && self
                .frames
                .as_ref()
                .is_some_and(|frames| frames.try_send((media.codec, media.data)).is_ok());
        if !delivered {
            // A full queue means the decoder fell behind: skip ahead.
            self.waiting = true;
            if self
                .asked
                .is_none_or(|at| at.elapsed() >= KEYFRAME_REQUEST_GAP)
            {
                self.asked = Some(Instant::now());
                shared.peer.request_keyframe(media.mid);
            }
        }
    }
}

impl Drop for ScreenView {
    fn drop(&mut self) {
        self.frames = None;
        if let Some(decoder) = self.decoder.take() {
            let _ = decoder.join();
        }
    }
}

/// Decodes a watched share to BGRA until its view closes, then removes its
/// picture. Buffers a viewer no longer holds are reused.
fn decode_screen(
    track: &str,
    received: &Receiver<(Codec, Arc<[u8]>)>,
    screens: &Mutex<BTreeMap<String, ScreenFrame>>,
) {
    let mut decoder = ScreenDecoder::default();
    let mut buffers: Vec<Arc<Vec<u8>>> = Vec::new();
    let mut sequence = 0u64;
    while let Ok((codec, frame)) = received.recv() {
        let slot = match buffers.iter().position(|b| Arc::strong_count(b) == 1) {
            Some(slot) => slot,
            None => {
                buffers.push(Arc::new(Vec::new()));
                buffers.len() - 1
            }
        };
        let Some(pixels) = Arc::get_mut(&mut buffers[slot]) else {
            continue;
        };
        let Ok(Some((width, height))) = decoder.decode_bgra(codec, &frame, pixels) else {
            continue;
        };
        sequence += 1;
        if let Ok(mut screens) = screens.lock() {
            screens.insert(
                track.to_owned(),
                ScreenFrame {
                    width: width as u32,
                    height: height as u32,
                    pixels: buffers[slot].clone(),
                    sequence,
                },
            );
        }
    }
    if let Ok(mut screens) = screens.lock() {
        screens.remove(track);
    }
}

/// A captured screen, for the engine that captured it.
pub enum ShareCapture {
    Webrtc(CapturedShare),
    Own(OwnCapture),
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

    pub fn share_settings(&self) -> Option<ShareSettings> {
        each!(self, s => s.share_settings())
    }
    pub fn set_watching(&mut self, participant: &str, watching: bool) {
        each!(self, s => s.set_watching(participant, watching))
    }
    pub fn share_ended(&self) -> bool {
        each!(self, s => s.share_ended())
    }

    /// Captures a share for this call's engine. The capture runs apart from
    /// the session, since the desktop's picker may stay open for a while.
    pub fn capture_share(
        &self,
        settings: ShareSettings,
        source: ShareSource,
        audio: bool,
        control: JoinControl,
    ) -> Pin<Box<dyn Future<Output = Result<Option<ShareCapture>, VoiceError>> + Send>> {
        match self {
            Self::Webrtc(_) => Box::pin(async move {
                let captured = NativeSession::capture_share(settings, source, audio, control);
                Ok(captured.await?.map(ShareCapture::Webrtc))
            }),
            Self::Own(_) => Box::pin(async move {
                let captured = RtcSession::capture_share(settings, source, audio, control);
                Ok(captured.await?.map(ShareCapture::Own))
            }),
        }
    }
    pub async fn publish_share(&mut self, captured: ShareCapture) -> Result<bool, VoiceError> {
        match (self, captured) {
            (Self::Webrtc(s), ShareCapture::Webrtc(captured)) => s.publish_share(captured).await,
            (Self::Own(s), ShareCapture::Own(captured)) => s.publish_share(captured).await,
            _ => Err(VoiceError::Local(
                "Couldn\u{2019}t start screen sharing. Try again.".into(),
            )),
        }
    }
    pub async fn stop_share(&mut self) -> Result<(), VoiceError> {
        each!(self, s => s.stop_share().await)
    }
    pub async fn confirm_share(&mut self) -> Result<(), VoiceError> {
        each!(self, s => s.confirm_share().await)
    }
}
