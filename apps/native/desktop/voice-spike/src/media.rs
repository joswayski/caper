#![allow(dead_code)]

#[path = "dpdfnet.rs"]
mod dpdfnet;
#[path = "input_processing.rs"]
mod input_processing;
#[path = "mic_test.rs"]
pub mod mic_test;
#[path = "screen_share.rs"]
pub mod screen_share;
// The caper-rtc engine, in the desktop client only; the standalone
// libwebrtc probe builds without it.
#[cfg(feature = "own-media")]
#[path = "rtc_session.rs"]
pub mod rtc_session;

#[cfg(all(test, target_os = "linux"))]
#[path = "sfu_smoke.rs"]
mod sfu_smoke;

pub use self::input_processing::AudioProcessingDiagnostics;
#[cfg(test)]
use self::input_processing::VoiceProcessor;
use self::input_processing::{InputProcessing, ProcessedVoice};
use self::mic_test::{MicTest, MicTestControl};
use self::screen_share::{AudioCapture, Capture, CaptureFailure, ShareSource, VideoSink};
use crate::state::AudioIntent;
use libwebrtc::MediaType;
use libwebrtc::audio_frame::AudioFrame;
use libwebrtc::audio_source::{AudioSourceOptions, native::NativeAudioSource};
use libwebrtc::media_stream_track::MediaStreamTrack;
use libwebrtc::peer_connection::{
    AnswerOptions, IceConnectionState, OfferOptions, PeerConnection, PeerConnectionState,
};
use libwebrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
use libwebrtc::peer_connection_factory::{
    ContinualGatheringPolicy, IceServer as RtcIceServer, PeerConnectionFactory, RtcConfiguration,
};
use libwebrtc::rtp_parameters::{DegradationPreference, RtpEncodingParameters};
use libwebrtc::rtp_sender::RtpSender;
use libwebrtc::rtp_transceiver::RtpTransceiver;
use libwebrtc::rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit};
use libwebrtc::session_description::{SdpType, SessionDescription};
use libwebrtc::stats::{IceCandidatePairState, IceCandidateType, RtcStats};
use libwebrtc::video_frame::native::VideoFrameBufferExt;
use libwebrtc::video_frame::{VideoBuffer, VideoFormatType};
use libwebrtc::video_source::VideoResolution;
use libwebrtc::video_source::native::NativeVideoSource;
use libwebrtc::video_stream::native::NativeVideoStream;
use libwebrtc::video_track::{RtcVideoTrack, VideoContentHint};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use reqwest::redirect::Policy;
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use url::Url;

const CONTROL_TIMEOUT: Duration = Duration::from_secs(25);
const ICE_TIMEOUT: Duration = Duration::from_secs(12);
#[cfg(test)]
const GATHER_TIMEOUT: Duration = Duration::from_secs(25);
const OPERATIONS: &[&str] = &[
    "join",
    "state",
    "leave",
    "snapshot",
    "publish",
    "subscribe",
    "negotiate",
    "close",
    "turn",
    "restart-ice",
    "restart-ice-ack",
    "share",
    "share-confirm",
    "share-stop",
];

/// Track kinds in rosters. Others may appear later: they are listed, never pulled.
pub const MICROPHONE: &str = "microphone";
/// A screen share's video.
pub const SCREEN: &str = "screen";
/// A screen share's computer sound.
pub const SCREEN_AUDIO: &str = "screenAudio";

/// What the API sets for every screen share in a call (the join response's
/// `screenShare`): how many may share at once, the quality cap, and the
/// "Still sharing?" timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareSettings {
    /// Simultaneous shares per call; 0 means sharing is off.
    pub max_shares: u32,
    pub max_height: u32,
    pub max_frame_rate: u32,
    pub max_bitrate_kbps: u32,
    /// "Still sharing?" appears this long after starting or last answering,
    pub check_after_seconds: u64,
    /// and the share stops if nobody answers within this.
    pub answer_within_seconds: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IceServer {
    pub urls: Value,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub credential: Option<String>,
}

impl IceServer {
    fn rtc(&self) -> Result<RtcIceServer, String> {
        let urls = match &self.urls {
            Value::String(url) => vec![url.clone()],
            Value::Array(urls) => urls
                .iter()
                .map(|url| {
                    url.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| "invalid ICE URL".to_owned())
                })
                .collect::<Result<_, _>>()?,
            _ => return Err("invalid ICE URL list".into()),
        };
        Ok(RtcIceServer {
            urls,
            username: self.username.clone().unwrap_or_default(),
            password: self.credential.clone().unwrap_or_default(),
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnGeneration {
    pub generation: String,
    pub refresh_after_ms: u64,
    pub expires_in_ms: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinResponse {
    pub token: String,
    pub id: String,
    pub ice_servers: Vec<IceServer>,
    pub turn: Option<TurnGeneration>,
    /// Absent from APIs without screen sharing.
    #[serde(default)]
    pub screen_share: Option<ShareSettings>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TurnResponse {
    ice_servers: Vec<IceServer>,
    turn: TurnGeneration,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub id: String,
    #[serde(default)]
    pub avatar_id: Option<i32>,
    /// A custom picture (`avatarAsset`/`avatarUrl`); old servers omit it.
    #[serde(default)]
    pub avatar_asset: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub name: String,
    pub muted: bool,
    pub deafened: bool,
    pub tracks: Vec<Track>,
}

impl Participant {
    /// Sharing their screen: the roster lists their screen track.
    pub fn sharing(&self) -> bool {
        self.tracks.iter().any(|track| track.kind == SCREEN)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Snapshot {
    pub participants: Vec<Participant>,
    #[serde(default)]
    pub revision: Option<u64>,
    #[serde(default, rename = "sessionStartedAt")]
    pub session_started_at: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diagnostics {
    pub received_bytes: u64,
    pub sent_bytes: u64,
    pub receive_bitrate: f64,
    pub send_bitrate: f64,
    pub packets_lost: i64,
    pub max_jitter_ms: f64,
    pub round_trip_ms: f64,
    pub route: &'static str,
    /// Connectivity checks on the selected pair, first sampled after joining.
    pub checks: Option<String>,
}

/// When each measured step of a join finished, for connection details.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JoinTiming {
    /// The publication answer was applied.
    pub published: Instant,
    /// The peer connection reached `connected`.
    pub connected: Instant,
    /// ICE reached `connected`/`completed`, when observed while waiting.
    pub ice_connected: Option<Instant>,
}

/// The web client's speaking cutoff: RMS of float PCM in [-1, 1].
pub const VOICE_ACTIVITY_THRESHOLD: f64 = 0.004;
/// 32 ms of 48 kHz mono PCM, the web client's sampling interval.
const VOICE_ACTIVITY_WINDOW: usize = 1_536;

/// RMS over consecutive 32 ms windows of decoded or published PCM.
#[derive(Default)]
pub(crate) struct LoudnessWindow {
    energy: f64,
    samples: usize,
}

impl LoudnessWindow {
    /// Some(loud) once at least one window completes, loud if any was.
    pub(crate) fn push(&mut self, pcm: &[i16]) -> Option<bool> {
        let mut loud = None;
        for &sample in pcm {
            let value = f64::from(sample) / 32_768.0;
            self.energy += value * value;
            self.samples += 1;
            if self.samples == VOICE_ACTIVITY_WINDOW {
                let window =
                    (self.energy / VOICE_ACTIVITY_WINDOW as f64).sqrt() >= VOICE_ACTIVITY_THRESHOLD;
                loud = Some(loud.unwrap_or(false) || window);
                *self = Self::default();
            }
        }
        loud
    }
}

/// When each voice last had a loud window. Remote entries are keyed by
/// participant through the roster's track owners.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoiceActivity {
    pub local: Option<Instant>,
    pub participants: BTreeMap<String, Instant>,
}

#[derive(Default)]
struct ActivityLog {
    local: Option<Instant>,
    tracks: BTreeMap<String, Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

/// Enumerate using a separate factory/ADM. Never changes an active call's
/// capture, output selection, or playout gate; None means platform default.
pub fn enumerate_audio_devices() -> Result<AudioDevices, String> {
    let factory = PeerConnectionFactory::default();
    factory.set_adm_recording_enabled(false);
    factory.set_adm_playout_enabled(false);
    if !factory.acquire_platform_adm() {
        return Err("native audio devices are unavailable".into());
    }
    let devices = AudioDevices {
        inputs: (0..factory.recording_devices().max(0) as u16)
            .map(|index| AudioDevice {
                id: factory.recording_device_guid(index),
                name: factory.recording_device_name(index),
            })
            .collect(),
        outputs: (0..factory.playout_devices().max(0) as u16)
            .map(|index| AudioDevice {
                id: factory.playout_device_guid(index),
                name: factory.playout_device_name(index),
            })
            .collect(),
    };
    factory.release_platform_adm();
    Ok(devices)
}

fn input_listed(factory: &PeerConnectionFactory, guid: &str) -> bool {
    (0..factory.recording_devices().max(0) as u16)
        .any(|index| factory.recording_device_guid(index) == guid)
}

fn select_device(factory: &PeerConnectionFactory, guid: &str, input: bool) -> bool {
    if guid.is_empty() {
        return false;
    }
    // The pinned SDK silently falls back to index 0 for an unknown GUID.
    // Validate first so a stale preference cannot select a different device.
    let count = if input {
        factory.recording_devices()
    } else {
        factory.playout_devices()
    };
    let found = (0..count.max(0) as u16).any(|index| {
        (if input {
            factory.recording_device_guid(index)
        } else {
            factory.playout_device_guid(index)
        }) == guid
    });
    found
        && if input {
            factory.set_recording_device_by_guid(guid)
        } else {
            factory.set_playout_device_by_guid(guid)
        }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Sdp {
    #[serde(rename = "type")]
    pub kind: String,
    pub sdp: String,
}

impl Sdp {
    fn parse(&self, expected: SdpType) -> Result<SessionDescription, String> {
        if self.kind != expected.to_string() {
            return Err(format!("unexpected SDP type {}", self.kind));
        }
        SessionDescription::parse(&self.sdp, expected).map_err(|error| error.to_string())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignalingResponse {
    session_description: Option<Sdp>,
    #[serde(default)]
    tracks: Vec<Mid>,
    #[serde(default)]
    requires_immediate_renegotiation: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct Mid {
    mid: String,
}

#[derive(Clone)]
pub struct MediaApi {
    root: Url,
    account_token: Option<String>,
    client: Client,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaError {
    pub operation: Option<String>,
    pub status: Option<u16>,
    pub code: Option<String>,
    pub error_id: Option<String>,
    pub detail: String,
}

impl MediaError {
    fn local(detail: impl Into<String>) -> Self {
        Self {
            operation: None,
            status: None,
            code: None,
            error_id: None,
            detail: detail.into(),
        }
    }

    pub fn denied(&self) -> bool {
        matches!(self.status, Some(401 | 403 | 404))
            && !matches!(self.code.as_deref(), Some("ice_restart_retry"))
    }

    pub fn retryable(&self) -> bool {
        self.code.as_deref() != Some("ice_restart_invalid")
            && (self.status.is_none()
                || self.status == Some(408)
                || matches!(self.status, Some(429 | 500..=599))
                || matches!(
                    self.code.as_deref(),
                    Some("ice_restart_pending" | "ice_restart_retry")
                ))
    }
}

impl std::fmt::Display for MediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.detail)
    }
}

#[derive(Debug)]
pub enum VoiceError {
    Media(MediaError),
    Local(String),
}

impl VoiceError {
    pub fn terminal(&self) -> bool {
        match self {
            Self::Media(error) => !error.retryable(),
            Self::Local(_) => true,
        }
    }
}

impl From<MediaError> for VoiceError {
    fn from(error: MediaError) -> Self {
        Self::Media(error)
    }
}

impl From<String> for VoiceError {
    fn from(detail: String) -> Self {
        Self::Local(detail)
    }
}

impl From<&str> for VoiceError {
    fn from(detail: &str) -> Self {
        Self::Local(detail.into())
    }
}

impl std::fmt::Display for VoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Media(error) => error.fmt(f),
            Self::Local(detail) => detail.fmt(f),
        }
    }
}

impl MediaApi {
    pub fn new(
        base: &Url,
        channel_id: Option<&str>,
        account_token: Option<String>,
    ) -> Result<Self, String> {
        if !base.username().is_empty() || base.password().is_some() {
            return Err("Caper API URLs cannot contain credentials".into());
        }
        let loopback = matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "::1"));
        if base.scheme() != "https" && !(base.scheme() == "http" && loopback) {
            return Err("media API requires HTTPS outside loopback".into());
        }
        if channel_id.is_some_and(|channel| {
            channel.len() != 12 || !channel.bytes().all(|byte| byte.is_ascii_alphanumeric())
        }) {
            return Err("invalid media channel".into());
        }
        let path = channel_id.map_or_else(
            || "api/media/".to_owned(),
            |channel| format!("api/channels/{channel}/media/"),
        );
        let root = base.join(&path).map_err(|_| "invalid media API URL")?;
        let client = Self::client().map_err(|_| "could not initialize media networking")?;
        Ok(Self {
            root,
            account_token,
            client,
        })
    }

    fn client() -> reqwest::Result<Client> {
        Client::builder()
            .timeout(CONTROL_TIMEOUT)
            .redirect(Policy::none())
            .user_agent("Caper-Desktop-Voice/0.1")
            .build()
    }

    /// The same API without connections pooled by another runtime.
    fn with_own_connection(&self) -> Self {
        Self {
            client: Self::client().unwrap_or_else(|_| self.client.clone()),
            ..self.clone()
        }
    }

    async fn post<T: for<'de> Deserialize<'de>>(
        &self,
        operation: &str,
        media_token: Option<&str>,
        body: Value,
    ) -> Result<T, MediaError> {
        self.send(operation, media_token, body)
            .await?
            .json()
            .await
            .map_err(|_| MediaError::local("Couldn\u{2019}t connect to the call. Try again."))
    }

    async fn send(
        &self,
        operation: &str,
        media_token: Option<&str>,
        body: Value,
    ) -> Result<Response, MediaError> {
        if !OPERATIONS.contains(&operation) {
            return Err(MediaError::local("unsupported media operation"));
        }
        let mut headers = HeaderMap::new();
        if let Some(token) = &self.account_token {
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {token}"))
                    .map_err(|_| MediaError::local("invalid account credential"))?,
            );
        }
        if let Some(token) = media_token {
            headers.insert(
                "x-caper-media-token",
                HeaderValue::from_str(token)
                    .map_err(|_| MediaError::local("invalid media capability"))?,
            );
        }
        let url = self
            .root
            .join(operation)
            .map_err(|_| MediaError::local("invalid media operation"))?;
        let mut attempt = 0u32;
        loop {
            let response = self
                .client
                .post(url.clone())
                .headers(headers.clone())
                .json(&body)
                .send()
                .await
                .map_err(|_| {
                    MediaError::local("Couldn\u{2019}t connect to the call. Check your connection.")
                })?;
            if response.status().is_success() {
                return Ok(response);
            }
            let status = response.status();
            let error_id = response
                .headers()
                .get("x-caper-error-id")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let error_body = response.json::<Value>().await.unwrap_or(Value::Null);
            let code = error_body["code"].as_str().map(str::to_owned);
            // Explicit admission rejection before any provider mutation: safe
            // to retry across a rolling API deploy with bounded backoff.
            if status.as_u16() == 503 && code.as_deref() == Some("api_draining") && attempt < 3 {
                tokio::time::sleep(Duration::from_millis(250 << attempt)).await;
                attempt += 1;
                continue;
            }
            return Err(MediaError {
                operation: Some(operation.into()),
                status: Some(status.as_u16()),
                code,
                error_id,
                detail: error_body["error"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        format!("Couldn\u{2019}t connect to the call ({}).", status.as_u16())
                    }),
            });
        }
    }

    async fn post_empty(
        &self,
        operation: &str,
        media_token: &str,
        body: Value,
    ) -> Result<(), MediaError> {
        self.send(operation, Some(media_token), body).await?;
        Ok(())
    }
}

pub struct NativeSession {
    api: MediaApi,
    local_control: JoinControl,
    silence_task: tokio::task::JoinHandle<()>,
    live_task: tokio::task::JoinHandle<()>,
    factory: PeerConnectionFactory,
    peer: PeerConnection,
    token: String,
    self_id: String,
    microphone: MediaStreamTrack,
    subscriptions: Arc<Mutex<BTreeMap<String, String>>>,
    state_sequence: u64,
    audio_intent: AudioIntent,
    turn: Option<TurnGeneration>,
    restart_sequence: u64,
    pending_restart: Option<PendingRestart>,
    previous_stats: Option<(Instant, u64, u64)>,
    join_timing: Option<JoinTiming>,
    checks: Option<String>,
    share_settings: Option<ShareSettings>,
    /// Participants whose screen share this call pulls.
    watching: BTreeSet<String>,
    share: Option<OwnShare>,
}

/// A screen being captured, ready to publish.
pub struct CapturedShare {
    capture: Capture,
    video: NativeVideoSource,
    audio: Option<(AudioCapture, NativeAudioSource)>,
}

/// Your screen share: its capture and the senders that carry it.
struct OwnShare {
    capture: Capture,
    _audio: Option<AudioCapture>,
    transceivers: Vec<RtpTransceiver>,
}

/// Stops a share's senders without renegotiating. The server closed their
/// MIDs; a later offer (ICE restart, the next share) lists them inactive.
fn retire(transceivers: &[RtpTransceiver]) {
    for transceiver in transceivers {
        let _ = transceiver.sender().set_track(None);
        let _ = transceiver.set_direction(RtpTransceiverDirection::Inactive);
    }
}

/// Small fixed-size ring of `Arc<Vec<u8>>` pixel buffers. Reuses a slot
/// whenever no UI consumer still holds it (`Arc::strong_count == 1`),
/// eliminating steady-state heap allocations during 1080p screen-share
/// rendering and local preview scaling.
#[derive(Default)]
pub(crate) struct FramePool {
    slots: [Option<Arc<Vec<u8>>>; 3],
    next: usize,
}

impl FramePool {
    /// Runs `fill` on a `&mut [u8]` of `len` bytes (reusing a pooled buffer
    /// when unshared) and returns the filled buffer as an `Arc<Vec<u8>>`.
    pub(crate) fn fill(&mut self, len: usize, fill: impl FnOnce(&mut [u8])) -> Arc<Vec<u8>> {
        for offset in 0..self.slots.len() {
            let idx = (self.next + offset) % self.slots.len();
            if self.slots[idx]
                .as_ref()
                .is_some_and(|slot| Arc::strong_count(slot) == 1)
            {
                let mut arc = self.slots[idx].take().expect("checked");
                if let Some(buf) = Arc::get_mut(&mut arc) {
                    if buf.len() != len {
                        buf.resize(len, 0);
                    }
                    fill(buf);
                    self.slots[idx] = Some(Arc::clone(&arc));
                    self.next = (idx + 1) % self.slots.len();
                    return arc;
                }
                self.slots[idx] = Some(arc);
            }
        }
        let mut buf = vec![0u8; len];
        fill(&mut buf);
        let arc = Arc::new(buf);
        let idx = self.next;
        self.slots[idx] = Some(Arc::clone(&arc));
        self.next = (idx + 1) % self.slots.len();
        arc
    }
}

/// A decoded frame as BGRA rows: width, height and pooled pixels.
fn bgra_picture(
    buffer: &dyn VideoBuffer,
    pool: &mut FramePool,
) -> Option<(u32, u32, Arc<Vec<u8>>)> {
    let converted;
    let i420 = match buffer.as_i420() {
        Some(i420) => i420,
        None => {
            converted = buffer.as_native()?.to_i420();
            &converted
        }
    };
    let (width, height) = (i420.width(), i420.height());
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = pool.fill(width as usize * height as usize * 4, |dst| {
        i420.to_argb(
            VideoFormatType::ARGB,
            dst,
            width * 4,
            width as i32,
            height as i32,
        );
    });
    Some((width, height, pixels))
}

struct PendingRestart {
    generation: TurnGeneration,
    sequence: u64,
    offer: Sdp,
    answer_applied: bool,
}

impl PendingRestart {
    async fn offer(&self, api: &MediaApi, token: &str) -> Result<SignalingResponse, MediaError> {
        api.post(
            "restart-ice",
            Some(token),
            json!({
                "generation":self.generation.generation,
                "sequence":self.sequence,
                "sessionDescription":self.offer,
            }),
        )
        .await
    }

    async fn ack(&self, api: &MediaApi, token: &str) -> Result<(), MediaError> {
        api.post_empty(
            "restart-ice-ack",
            token,
            json!({
                "generation":self.generation.generation,
                "sequence":self.sequence,
            }),
        )
        .await
    }
}

struct SetupGuard {
    api: MediaApi,
    factory: PeerConnectionFactory,
    peer: Option<PeerConnection>,
    token: String,
    armed: bool,
    silence_task: Option<tokio::task::JoinHandle<()>>,
    live_task: Option<tokio::task::JoinHandle<()>>,
    capture: Option<MicTestControl>,
}

impl Drop for SetupGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.factory.set_adm_recording_enabled(false);
        self.factory.set_adm_playout_enabled(false);
        if let Some(task) = self.silence_task.take() {
            task.abort();
        }
        if let Some(task) = self.live_task.take() {
            task.abort();
        }
        if let Some(capture) = self.capture.take() {
            capture.cancel();
        }
        if let Some(peer) = &self.peer {
            peer.close();
        }
        self.factory.release_platform_adm();
        detached_leave(self.api.clone(), self.token.clone());
    }
}

/// Leaves on a thread and connection of its own. The joining runtime is often
/// shutting down by now, and a pooled connection it opened dies with it; a lost
/// leave would keep you listed in the call until your lease expires.
fn detached_leave(api: MediaApi, token: String) {
    std::thread::spawn(move || {
        let api = api.with_own_connection();
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async {
            for delay in [0, 1, 3] {
                tokio::time::sleep(Duration::from_secs(delay)).await;
                match api.post_empty("leave", &token, json!({})).await {
                    // The service answered; only its own failures are worth retrying.
                    Err(error) if error.status.is_none_or(|status| status >= 500) => {}
                    _ => return,
                }
            }
        });
    });
}

/// Validates saved devices on a single `PeerConnectionFactory` that `join`
/// reuses when the seat is granted, avoiding a throwaway factory + ADM init.
fn prepare_saved_device_factory(
    input: Option<&str>,
    output: Option<&str>,
) -> Result<Option<PeerConnectionFactory>, String> {
    if input.is_none() && output.is_none() {
        return Ok(None);
    }
    let factory = PeerConnectionFactory::default();
    factory.set_adm_recording_enabled(false);
    factory.set_adm_playout_enabled(false);
    if !factory.acquire_platform_adm() {
        return Err("native audio devices are unavailable".into());
    }
    let missing_input = input.is_some_and(|id| !input_listed(&factory, id));
    let missing_output = !missing_input
        && output.is_some_and(|id| {
            !(0..factory.playout_devices().max(0) as u16)
                .any(|index| factory.playout_device_guid(index) == id)
        });
    if missing_input {
        factory.release_platform_adm();
        return Err("selected microphone is unavailable".into());
    }
    if missing_output {
        factory.release_platform_adm();
        return Err("selected speaker is unavailable".into());
    }
    Ok(Some(factory))
}

fn monotonic_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let epoch = EPOCH.get_or_init(Instant::now);
    // Offset by 1 so 0 unambiguously means "never observed".
    epoch.elapsed().as_millis().min(u128::from(u64::MAX - 1)) as u64 + 1
}

/// Shared local screen-share preview sink with observation tracking so
/// `scale_bgra` is skipped while no UI is polling the preview.
#[derive(Clone)]
pub(crate) struct OwnScreenPreview {
    pub(crate) frame: Arc<Mutex<Option<ScreenFrame>>>,
    observed_ms: Arc<AtomicU64>,
}

impl OwnScreenPreview {
    fn new() -> Self {
        Self {
            frame: Arc::new(Mutex::new(None)),
            observed_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    fn mark_observed(&self) {
        self.observed_ms.store(monotonic_ms(), Ordering::Relaxed);
    }

    pub(crate) fn is_observed(&self) -> bool {
        let last = self.observed_ms.load(Ordering::Relaxed);
        last != 0 && monotonic_ms().saturating_sub(last) <= 1_000
    }

    fn clear(&self) {
        self.observed_ms.store(0, Ordering::Relaxed);
        if let Ok(mut guard) = self.frame.lock() {
            *guard = None;
        }
    }
}

#[derive(Clone)]
pub struct JoinControl {
    stop: watch::Sender<bool>,
    local: Arc<Mutex<Option<LocalAudio>>>,
    audio: Arc<Mutex<(bool, bool)>>,
    activated: Arc<AtomicBool>,
    testing: Arc<AtomicBool>,
    capture: Arc<Mutex<Option<MicTestControl>>>,
    /// An unmuted call's input could not be opened; the call takes this.
    capture_failed: Arc<AtomicBool>,
    device_intent: Arc<Mutex<DeviceIntent>>,
    input_processing: Arc<Mutex<InputProcessing>>,
    processing_diagnostics: Arc<Mutex<Option<AudioProcessingDiagnostics>>>,
    playback: Arc<Mutex<PlaybackState>>,
    activity: Arc<Mutex<ActivityLog>>,
    /// Incremented whenever [`Self::record_loud`] records a loud audio window
    /// so the 10 Hz poll skips locking and cloning maps while quiet.
    activity_rev: Arc<AtomicU64>,
    /// Runs once with the media token as soon as the server admits the join,
    /// so the caller can open its live updates while media is still connecting.
    issued: Arc<Mutex<Option<IssuedHook>>>,
    /// The latest picture of each pulled screen, by track.
    screens: Arc<Mutex<BTreeMap<String, ScreenFrame>>>,
    /// The latest local preview frame of your own active screen share.
    own_screen: OwnScreenPreview,
}

type IssuedHook = Box<dyn FnOnce(&str) + Send>;

/// A watched screen's latest picture: `width * 4` bytes per row, in BGRA
/// byte order (Windows' and GDK's native 32-bit layout).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
    /// Counts this track's frames, so a view uploads each picture once.
    pub sequence: u64,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct DeviceIntent {
    // Outer None means no UI override yet; inner None selects system default.
    input: Option<Option<String>>,
    output: Option<Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackPlayback {
    pub gain_percent: u16,
    pub muted: bool,
}

struct PlaybackState {
    master_percent: u16,
    per_track: BTreeMap<String, TrackPlayback>,
    per_participant: BTreeMap<String, TrackPlayback>,
    track_owners: BTreeMap<String, String>,
    /// Each listed track's kind (`MICROPHONE`, `SCREEN`, …).
    track_kinds: BTreeMap<String, String>,
    tracks: BTreeMap<String, MediaStreamTrack>,
    /// Per-track live flag so 100 Hz metering and 60 Hz video loops don't lock
    /// `PlaybackState` on every frame just to check whether the track remains.
    track_live: BTreeMap<String, Arc<AtomicBool>>,
    /// Last applied audio volume bits per track so periodic reconciliation skips
    /// redundant WebRTC signaling-thread calls when nothing changed.
    applied_audio: BTreeMap<String, u64>,
    applied_video: BTreeSet<String>,
    roster_reconciled: bool,
    silenced: bool,
}

impl PlaybackState {
    fn effective_volume(&self, id: &str) -> f64 {
        let track = self.per_track.get(id);
        let participant = self
            .track_owners
            .get(id)
            .and_then(|owner| self.per_participant.get(owner));
        if self.silenced
            || track.is_some_and(|preference| preference.muted)
            || participant.is_some_and(|preference| preference.muted)
        {
            0.0
        } else {
            let percent = participant
                .or(track)
                .map_or(100, |value| value.gain_percent);
            f64::from(self.master_percent) * f64::from(percent) / 10_000.0
        }
    }

    fn apply_track(&mut self, id: &str, track: &MediaStreamTrack) {
        let MediaStreamTrack::Audio(audio) = track else {
            // A screen plays muted in its viewer whatever its sound does.
            if self.applied_video.insert(id.to_owned()) {
                track.set_enabled(true);
            }
            return;
        };
        let volume = self.effective_volume(id);
        let bits = volume.to_bits();
        if self.applied_audio.get(id) == Some(&bits) {
            return;
        }
        // This is WebRTC's per-source software volume, not system volume.
        audio.set_volume(volume);
        track.set_enabled(volume > 0.0);
        self.applied_audio.insert(id.to_owned(), bits);
    }

    fn apply_all(&mut self) {
        let ids: Vec<String> = self.tracks.keys().cloned().collect();
        for id in ids {
            if let Some(track) = self.tracks.get(&id).cloned() {
                self.apply_track(&id, &track);
            }
        }
    }
}

struct LocalAudio {
    factory: PeerConnectionFactory,
    peer: PeerConnection,
    sender: RtpSender,
    microphone: MediaStreamTrack,
    capture: MicTestControl,
    source: NativeAudioSource,
    silence: MediaStreamTrack,
    on_microphone: bool,
    sending_silence: watch::Sender<bool>,
}

impl LocalAudio {
    fn silence(&self) {
        self.microphone.set_enabled(false);
        self.source.clear_buffer();
        self.capture.cancel();
        self.sending_silence.send_replace(false);
        self.factory.set_adm_recording_enabled(false);
        self.factory.set_adm_playout_enabled(false);
        self.peer.close();
    }
}

#[cfg(test)]
async fn publish_processed_input(
    source: &NativeAudioSource,
    processor: &mut VoiceProcessor,
    frame: &AudioFrame<'_>,
    settings: InputProcessing,
) -> Result<(), String> {
    let data = processor.process(frame.data.as_ref(), settings);
    source
        .capture_frame(&AudioFrame {
            data: data.into(),
            sample_rate: 48_000,
            num_channels: 1,
            samples_per_channel: frame.samples_per_channel,
        })
        .await
        .map_err(|error| error.to_string())
}

enum DenoiseReply {
    Processed(Result<(Vec<i16>, Vec<i16>, AudioProcessingDiagnostics), String>),
    Reset(AudioProcessingDiagnostics),
}

enum DenoiseCommand {
    Process {
        pcm: Vec<i16>,
        out: Vec<i16>,
        settings: InputProcessing,
    },
    Reset,
}

/// Persistent OS worker thread owning one `ProcessedVoice` session so live
/// capture avoids 100×/s `spawn_blocking` dispatches, avoids per-hop oneshot
/// allocations, and resets recurrent state in place across mute/unmute without
/// recompiling the ONNX model.
struct DenoiseWorker {
    tx: std::sync::mpsc::SyncSender<DenoiseCommand>,
    reply_rx: tokio::sync::mpsc::Receiver<DenoiseReply>,
    pcm_buf: Vec<i16>,
    out_buf: Vec<i16>,
    diagnostics: AudioProcessingDiagnostics,
}

impl DenoiseWorker {
    async fn start() -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<DenoiseCommand>(4);
        let (reply_tx, mut reply_rx) = tokio::sync::mpsc::channel::<DenoiseReply>(1);
        std::thread::Builder::new()
            .name("caper-voice-dsp".into())
            .spawn(move || {
                let mut processor = ProcessedVoice::new();
                if reply_tx
                    .blocking_send(DenoiseReply::Reset(processor.diagnostics()))
                    .is_err()
                {
                    return;
                }
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        DenoiseCommand::Reset => {
                            processor.reset();
                            let _ = reply_tx
                                .blocking_send(DenoiseReply::Reset(processor.diagnostics()));
                        }
                        DenoiseCommand::Process {
                            pcm,
                            mut out,
                            settings,
                        } => {
                            let started = Instant::now();
                            out.resize(pcm.len(), 0);
                            let result = processor.process_enhanced(&pcm, settings, &mut out);
                            processor.observe_wall_time(started.elapsed());
                            let diag = processor.diagnostics();
                            let _ = reply_tx.blocking_send(DenoiseReply::Processed(
                                result.map(|()| (pcm, out, diag)),
                            ));
                        }
                    }
                }
            })
            .map_err(|error| format!("microphone processing worker failed to start: {error}"))?;
        let diagnostics = match reply_rx.recv().await {
            Some(DenoiseReply::Reset(diag)) => diag,
            _ => return Err("microphone processing worker stopped".to_owned()),
        };
        Ok(Self {
            tx,
            reply_rx,
            pcm_buf: Vec::with_capacity(480),
            out_buf: vec![0; 480],
            diagnostics,
        })
    }

    fn diagnostics(&self) -> AudioProcessingDiagnostics {
        self.diagnostics
    }

    async fn reset(&mut self) -> Result<(), String> {
        self.tx
            .send(DenoiseCommand::Reset)
            .map_err(|_| "microphone processing worker stopped".to_owned())?;
        match self.reply_rx.recv().await {
            Some(DenoiseReply::Reset(diagnostics)) => {
                self.diagnostics = diagnostics;
                Ok(())
            }
            _ => Err("microphone processing worker stopped".to_owned()),
        }
    }

    async fn process(
        &mut self,
        input: &[i16],
        settings: InputProcessing,
    ) -> Result<&[i16], String> {
        self.pcm_buf.clear();
        self.pcm_buf.extend_from_slice(input);
        let pcm = std::mem::take(&mut self.pcm_buf);
        let out = std::mem::take(&mut self.out_buf);
        self.tx
            .send(DenoiseCommand::Process { pcm, out, settings })
            .map_err(|_| "microphone processing worker stopped".to_owned())?;
        let (pcm, out, diagnostics) = match self.reply_rx.recv().await {
            Some(DenoiseReply::Processed(result)) => result?,
            _ => return Err("microphone processing worker stopped".to_owned()),
        };
        self.pcm_buf = pcm;
        self.out_buf = out;
        self.diagnostics = diagnostics;
        Ok(&self.out_buf)
    }
}

async fn publish_denoised_input(
    source: &NativeAudioSource,
    worker: &mut DenoiseWorker,
    frame: &AudioFrame<'_>,
    settings: InputProcessing,
    capture: &MicTestControl,
    epoch: u64,
    published: impl FnOnce(&[i16]),
) -> Result<(), String> {
    let data = worker.process(frame.data.as_ref(), settings).await?;
    let frame = AudioFrame {
        data: std::borrow::Cow::Borrowed(data),
        sample_rate: 48_000,
        num_channels: 1,
        samples_per_channel: frame.samples_per_channel,
    };
    if capture.publish_if_current(source, &frame, epoch)? {
        published(frame.data.as_ref());
    }
    Ok(())
}

impl JoinControl {
    pub fn new() -> Self {
        let (stop, _) = watch::channel(false);
        Self {
            stop,
            local: Arc::new(Mutex::new(None)),
            audio: Arc::new(Mutex::new((false, false))),
            activated: Arc::new(AtomicBool::new(false)),
            testing: Arc::new(AtomicBool::new(false)),
            capture: Arc::new(Mutex::new(None)),
            capture_failed: Arc::new(AtomicBool::new(false)),
            device_intent: Arc::new(Mutex::new(DeviceIntent::default())),
            input_processing: Arc::new(Mutex::new(InputProcessing::default())),
            processing_diagnostics: Arc::new(Mutex::new(None)),
            playback: Arc::new(Mutex::new(PlaybackState {
                master_percent: 100,
                per_track: BTreeMap::new(),
                per_participant: BTreeMap::new(),
                track_owners: BTreeMap::new(),
                track_kinds: BTreeMap::new(),
                tracks: BTreeMap::new(),
                track_live: BTreeMap::new(),
                applied_audio: BTreeMap::new(),
                applied_video: BTreeSet::new(),
                roster_reconciled: false,
                silenced: true,
            })),
            activity: Arc::new(Mutex::new(ActivityLog::default())),
            activity_rev: Arc::new(AtomicU64::new(0)),
            issued: Arc::new(Mutex::new(None)),
            screens: Arc::new(Mutex::new(BTreeMap::new())),
            own_screen: OwnScreenPreview::new(),
        }
    }

    /// The latest picture of `participant`'s screen, while it is pulled.
    pub fn screen_frame(&self, participant: &str) -> Option<ScreenFrame> {
        let track = {
            let playback = self.playback.lock().ok()?;
            playback
                .track_owners
                .iter()
                .find(|(track, owner)| {
                    owner.as_str() == participant
                        && playback.track_kinds.get(*track).map(String::as_str) == Some(SCREEN)
                })
                .map(|(track, _)| track.clone())?
        };
        self.screens.lock().ok()?.get(&track).cloned()
    }

    /// The latest local preview picture of your own screen share.
    pub fn own_screen_frame(&self) -> Option<ScreenFrame> {
        self.own_screen.mark_observed();
        self.own_screen.frame.lock().ok()?.clone()
    }

    pub(crate) fn own_screen_sink(&self) -> OwnScreenPreview {
        self.own_screen.clone()
    }

    pub(crate) fn clear_own_screen(&self) {
        self.own_screen.clear();
    }

    fn track_kind(&self, id: &str) -> Option<String> {
        self.playback.lock().ok()?.track_kinds.get(id).cloned()
    }

    /// Converts a pulled screen's decoded frames for the viewer on a dedicated
    /// thread so I420→BGRA conversion never blocks the Tokio runtime. Ends with
    /// the call or once the track is no longer pulled.
    async fn render_remote_video(self, id: String, track: RtcVideoTrack, live: Arc<AtomicBool>) {
        let mut stream = NativeVideoStream::new(track);
        let mut stopped = self.stop.subscribe();
        let (tx, rx) = std::sync::mpsc::sync_channel::<libwebrtc::video_frame::BoxVideoBuffer>(1);
        let screens = self.screens.clone();
        let track_id = id.clone();
        let converter = std::thread::Builder::new()
            .name("caper-remote-video".into())
            .spawn(move || {
                let mut sequence = 0_u64;
                let mut pool = FramePool::default();
                while let Ok(buffer) = rx.recv() {
                    let Some((width, height, pixels)) = bgra_picture(buffer.as_ref(), &mut pool)
                    else {
                        continue;
                    };
                    sequence += 1;
                    if let Ok(mut screens) = screens.lock() {
                        screens.insert(
                            track_id.clone(),
                            ScreenFrame {
                                width,
                                height,
                                pixels,
                                sequence,
                            },
                        );
                    }
                }
            })
            .ok();
        while !*stopped.borrow() {
            let frame = tokio::select! {
                biased;
                _ = stopped.changed() => continue,
                frame = stream.next_frame() => frame,
            };
            let Some(frame) = frame else {
                break;
            };
            if !live.load(Ordering::Acquire) {
                break;
            }
            if converter.is_some() {
                // Drop stale frames if conversion lags instead of blocking audio/signaling.
                let _ = tx.try_send(frame.buffer);
            }
        }
        drop(tx);
        if let Some(handle) = converter {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = handle.join();
            })
            .await;
        }
        stream.close();
        if let Ok(mut screens) = self.screens.lock() {
            screens.remove(&id);
        }
    }

    /// Calls `hook` with the media token once the server admits this join,
    /// before the microphone and transport are set up.
    pub fn on_issued(&self, hook: impl FnOnce(&str) + Send + 'static) {
        if let Ok(mut issued) = self.issued.lock() {
            *issued = Some(Box::new(hook));
        }
    }

    fn issue(&self, token: &str) {
        let hook = self.issued.lock().ok().and_then(|mut issued| issued.take());
        if let Some(hook) = hook {
            hook(token);
        }
    }

    /// Monotonic counter bumped whenever any local or remote track records a
    /// loud audio window.
    pub fn activity_revision(&self) -> u64 {
        self.activity_rev.load(Ordering::Acquire)
    }

    /// Last loud 32 ms window of the published microphone and of each
    /// current remote track, mapped to its roster owner.
    pub fn voice_activity(&self) -> VoiceActivity {
        let (local, tracks) = match self.activity.lock() {
            Ok(log) => (log.local, log.tracks.clone()),
            Err(_) => return VoiceActivity::default(),
        };
        let mut participants = BTreeMap::new();
        if let Ok(playback) = self.playback.lock() {
            for (track, loud) in tracks {
                if playback.tracks.contains_key(&track)
                    && let Some(owner) = playback.track_owners.get(&track)
                {
                    let latest = participants.entry(owner.clone()).or_insert(loud);
                    *latest = (*latest).max(loud);
                }
            }
        }
        VoiceActivity {
            local,
            participants,
        }
    }

    fn record_loud(&self, track: Option<&str>) {
        if let Ok(mut log) = self.activity.lock() {
            let now = Instant::now();
            match track {
                Some(track) => {
                    if let Some(entry) = log.tracks.get_mut(track) {
                        *entry = now;
                    } else {
                        log.tracks.insert(track.to_owned(), now);
                    }
                }
                None => log.local = Some(now),
            }
            self.activity_rev.fetch_add(1, Ordering::Release);
        }
    }

    /// Measures decoded PCM from WebRTC's sink, before local volume, as the
    /// web client analyses the received stream. Ends with the call or track.
    async fn meter_remote_track(
        self,
        id: String,
        track: libwebrtc::audio_track::RtcAudioTrack,
        live: Arc<AtomicBool>,
    ) {
        let mut stream = libwebrtc::audio_stream::native::NativeAudioStream::new(track, 48_000, 1);
        let mut stopped = self.stop.subscribe();
        let mut window = LoudnessWindow::default();
        while !*stopped.borrow() {
            let frame = tokio::select! {
                biased;
                _ = stopped.changed() => continue,
                frame = stream.next_frame() => frame,
            };
            let Some(frame) = frame else {
                break;
            };
            if !live.load(Ordering::Acquire) {
                break;
            }
            if window.push(frame.data.as_ref()) == Some(true) {
                self.record_loud(Some(&id));
            }
        }
        stream.close();
    }

    pub fn cancel(&self) {
        self.stop.send_replace(true);
        self.activated.store(false, Ordering::Release);
        self.testing.store(false, Ordering::Release);
        let capture = self.capture.lock().ok().and_then(|mut c| c.take());
        if let Some(capture) = capture {
            capture.cancel();
        }
        let local = self.local.lock().ok().and_then(|mut l| l.take());
        if let Some(local) = local {
            local.silence();
        }
        let tracks = if let Ok(mut playback) = self.playback.lock() {
            playback.silenced = true;
            playback.apply_all();
            for live in playback.track_live.values() {
                live.store(false, Ordering::Release);
            }
            playback.track_live.clear();
            playback.applied_audio.clear();
            playback.applied_video.clear();
            std::mem::take(&mut playback.tracks)
        } else {
            BTreeMap::new()
        };
        drop(tracks);
        if let Ok(mut screens) = self.screens.lock() {
            screens.clear();
        }
    }

    /// Sanitized actual denoiser state, updated only by the local PCM worker.
    /// None means capture processing has not initialized yet.
    pub fn audio_processing_diagnostics(&self) -> Option<AudioProcessingDiagnostics> {
        self.processing_diagnostics
            .lock()
            .ok()
            .and_then(|state| *state)
    }

    pub fn is_cancelled(&self) -> bool {
        *self.stop.borrow()
    }

    pub fn set_input_processing(&self, gain_percent: u16, strength: u8) -> Result<(), String> {
        if gain_percent > 200 || strength > 100 {
            return Err("input gain must be 0–200 and processing strength 0–100".into());
        }
        let local = self.local.lock().map_err(|_| "local audio unavailable")?;
        let mut processing = self
            .input_processing
            .lock()
            .map_err(|_| "input processing unavailable")?;
        let was_zero = processing.gain_percent == 0;
        if gain_percent == 0 && !was_zero {
            if let Some(local) = local.as_ref() {
                local.microphone.set_enabled(false);
                local.capture.set_live_recording(false)?;
                local.source.clear_buffer();
            } else if let Some(capture) = self
                .capture
                .lock()
                .map_err(|_| "local capture unavailable")?
                .as_ref()
            {
                capture.set_live_recording(false)?;
            }
        }
        *processing = InputProcessing {
            gain_percent,
            strength,
        };
        drop(processing);
        drop(local);
        if was_zero != (gain_percent == 0) {
            self.enforce_local_audio()?;
        }
        Ok(())
    }

    pub fn select_input(&self, guid: &str) -> Result<(), String> {
        self.select_input_route(Some(guid), true)
    }

    pub fn select_default_input(&self) -> Result<(), String> {
        self.select_input_route(None, true)
    }

    /// The input in use went away: capture moves to `guid`, or to the system
    /// default. There is no previous input to fall back to, so a failure
    /// leaves capture closed for the caller to mute, and never ends the call.
    pub fn replace_lost_input(&self, guid: Option<&str>) -> Result<(), String> {
        self.select_input_route(guid, false)?;
        // A failed open closed capture; an unmuted call opens it again.
        self.enforce_local_audio()
    }

    /// Whether an unmuted call's input failed to open since the last call
    /// of this. Capture is closed; the call itself is unaffected.
    pub fn take_capture_failure(&self) -> bool {
        self.capture_failed.swap(false, Ordering::AcqRel)
    }

    fn select_input_route(&self, guid: Option<&str>, fallback: bool) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("voice call was stopped".into());
        }
        let result = {
            let mut intent = self
                .device_intent
                .lock()
                .map_err(|_| "device intent unavailable")?;
            let mut local = self.local.lock().map_err(|_| "local audio unavailable")?;
            let capture = self
                .capture
                .lock()
                .map_err(|_| "local capture unavailable")?;
            let was_enabled = local
                .as_ref()
                .is_some_and(|audio| audio.microphone.enabled());
            if let Some(audio) = local.as_mut() {
                audio.microphone.set_enabled(false);
                audio.source.clear_buffer();
            }
            let mut reverted = false;
            let result = capture.as_ref().map(|capture| {
                let chosen = match guid {
                    Some(guid) => capture.select_input(guid),
                    None => capture.select_default_input(),
                };
                if chosen.is_err() && fallback {
                    // An unplugged or busy microphone keeps the call on the one
                    // in use before this switch; only if that fails too does
                    // the call end.
                    reverted = match intent.input.as_ref() {
                        Some(Some(previous)) => capture.select_input(previous),
                        _ => capture.select_default_input(),
                    }
                    .and_then(|()| capture.set_live_recording(was_enabled))
                    .is_ok();
                }
                chosen
            });
            if let Some(audio) = local.as_mut() {
                audio.source.clear_buffer();
                if was_enabled
                    && (reverted || result.as_ref().is_none_or(Result::is_ok))
                    && !self.is_cancelled()
                {
                    audio.microphone.set_enabled(true);
                }
            }
            // Without a fallback the old input is gone either way.
            if !fallback || result.as_ref().is_none_or(Result::is_ok) {
                intent.input = Some(guid.map(str::to_owned));
            }
            (result.unwrap_or(Ok(())), reverted)
        };
        let (result, reverted) = result;
        if result.is_err() && !reverted && fallback {
            self.cancel();
        }
        result
    }

    pub fn select_output(&self, guid: &str) -> Result<(), String> {
        self.select_output_route(Some(guid))
    }

    pub fn select_default_output(&self) -> Result<(), String> {
        self.select_output_route(None)
    }

    fn select_output_route(&self, guid: Option<&str>) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("voice call was stopped".into());
        }
        let result = {
            let mut intent = self
                .device_intent
                .lock()
                .map_err(|_| "device intent unavailable")?;
            let local = self.local.lock().map_err(|_| "local audio unavailable")?;
            let mut reverted = false;
            let result = local.as_ref().map(|local| {
                if match guid {
                    Some(guid) => select_device(&local.factory, guid, false),
                    None => local.factory.select_default_playout_device(),
                } {
                    return Ok(());
                }
                // Keep playing on the speaker in use before this switch.
                reverted = match intent.output.as_ref() {
                    Some(Some(previous)) => select_device(&local.factory, previous, false),
                    _ => local.factory.select_default_playout_device(),
                };
                if !reverted {
                    local.factory.set_adm_playout_enabled(false);
                }
                Err("selected speaker is unavailable".into())
            });
            if result.as_ref().is_none_or(Result::is_ok) {
                intent.output = Some(guid.map(str::to_owned));
            }
            (result.unwrap_or(Ok(())), reverted)
        };
        let (result, reverted) = result;
        if result.is_err() && !reverted {
            self.cancel();
        }
        result
    }

    pub fn set_local_audio(&self, muted: bool, deafened: bool) -> Result<(), String> {
        self.update_local_audio(Some((muted, deafened)), None)
    }

    pub fn enforce_local_audio(&self) -> Result<(), String> {
        self.update_local_audio(None, None)
    }

    fn update_local_audio(
        &self,
        intent: Option<(bool, bool)>,
        mic_test: Option<bool>,
    ) -> Result<(), String> {
        // Serialize intent reads with both device application and intent writes.
        // A worker must never copy old intent, wait behind a UI mute, and then
        // overwrite that newer mute while enforcing its stale copy.
        let mut local = self.local.lock().map_err(|_| "local audio unavailable")?;
        if let Some(testing) = mic_test {
            self.testing.store(testing, Ordering::Release);
        }
        let mut audio = self
            .audio
            .lock()
            .map_err(|_| "local audio intent unavailable")?;
        if let Some(intent) = intent {
            *audio = intent;
        }
        let (muted, deafened) = *audio;
        if let Some(local) = local.as_mut() {
            let active = self.activated.load(Ordering::Acquire) && !self.is_cancelled();
            let gain_enabled = self
                .input_processing
                .lock()
                .map_err(|_| "input processing unavailable")?
                .gain_percent
                > 0;
            if active && !muted && gain_enabled && !self.testing.load(Ordering::Acquire) {
                // Swap to the device only after this exact attempt is ready.
                if !local.on_microphone {
                    local.source.clear_buffer();
                    local
                        .sender
                        .set_track(Some(local.microphone.clone()))
                        .map_err(|error| error.to_string())?;
                    local.on_microphone = true;
                    local.sending_silence.send_replace(false);
                }
                local.capture.set_live_recording(true)?;
                local.microphone.set_enabled(true);
            } else {
                // Muting stops physical capture, but a zero-PCM source keeps
                // the published audio MID alive for remote subscription.
                local.microphone.set_enabled(false);
                local.capture.set_live_recording(false)?;
                local.source.clear_buffer();
                if !self.is_cancelled() && local.on_microphone {
                    local
                        .sender
                        .set_track(Some(local.silence.clone()))
                        .map_err(|error| error.to_string())?;
                    local.on_microphone = false;
                    local.sending_silence.send_replace(true);
                }
            }
            local.factory.set_adm_playout_enabled(active && !deafened);
        }
        let mut playback = self.playback.lock().map_err(|_| "playback unavailable")?;
        playback.silenced =
            self.is_cancelled() || !self.activated.load(Ordering::Acquire) || deafened;
        playback.apply_all();
        Ok(())
    }

    pub fn set_playback_preferences(
        &self,
        master_percent: u16,
        per_track: &BTreeMap<String, TrackPlayback>,
    ) -> Result<(), String> {
        if master_percent > 200 || per_track.values().any(|value| value.gain_percent > 200) {
            return Err("playback gain must be between 0 and 200 percent".into());
        }
        let mut playback = self.playback.lock().map_err(|_| "playback unavailable")?;
        playback.master_percent = master_percent;
        playback.per_track = per_track.clone();
        playback.apply_all();
        Ok(())
    }

    pub fn set_participant_playback_preferences(
        &self,
        master_percent: u16,
        per_participant: &BTreeMap<String, TrackPlayback>,
    ) -> Result<(), String> {
        if master_percent > 200
            || per_participant
                .values()
                .any(|value| value.gain_percent > 200)
        {
            return Err("playback gain must be between 0 and 200 percent".into());
        }
        let mut playback = self.playback.lock().map_err(|_| "playback unavailable")?;
        playback.master_percent = master_percent;
        playback.per_participant = per_participant.clone();
        playback.apply_all();
        Ok(())
    }

    fn reconcile_participants(&self, snapshot: &Snapshot) -> Result<(), String> {
        let mut playback = self.playback.lock().map_err(|_| "playback unavailable")?;
        let owners: BTreeMap<String, String> = snapshot
            .participants
            .iter()
            .flat_map(|participant| {
                participant
                    .tracks
                    .iter()
                    .map(move |track| (track.id.clone(), participant.id.clone()))
            })
            .collect();
        playback.track_kinds = snapshot
            .participants
            .iter()
            .flat_map(|participant| participant.tracks.iter())
            .map(|track| (track.id.clone(), track.kind.clone()))
            .collect();
        let previous = std::mem::take(&mut playback.track_owners);
        let mut removed = Vec::new();
        playback.tracks.retain(|id, track| {
            if owners.contains_key(id) && owners.get(id) == previous.get(id) {
                return true;
            }
            track.set_enabled(false);
            if let MediaStreamTrack::Audio(audio) = track {
                audio.set_volume(0.0);
            }
            removed.push(id.clone());
            false
        });
        for id in removed {
            if let Some(live) = playback.track_live.remove(&id) {
                live.store(false, Ordering::Release);
            }
            playback.applied_audio.remove(&id);
            playback.applied_video.remove(&id);
        }
        playback.track_owners = owners;
        playback.roster_reconciled = true;
        playback.apply_all();
        Ok(())
    }

    fn add_remote_track(&self, id: String, track: MediaStreamTrack) -> Option<Arc<AtomicBool>> {
        if let Ok(mut playback) = self.playback.lock() {
            if self.is_cancelled()
                || (playback.roster_reconciled && !playback.track_owners.contains_key(&id))
            {
                track.set_enabled(false);
                if let MediaStreamTrack::Audio(audio) = &track {
                    audio.set_volume(0.0);
                }
                return None;
            }
            playback.applied_audio.remove(&id);
            playback.applied_video.remove(&id);
            playback.apply_track(&id, &track);
            let live = Arc::new(AtomicBool::new(true));
            if let Some(prev) = playback.track_live.insert(id.clone(), live.clone()) {
                prev.store(false, Ordering::Release);
            }
            playback.tracks.insert(id, track);
            Some(live)
        } else {
            track.set_enabled(false);
            None
        }
    }

    fn remove_remote_track(&self, id: &str) {
        if let Ok(mut playback) = self.playback.lock() {
            if let Some(live) = playback.track_live.remove(id) {
                live.store(false, Ordering::Release);
            }
            playback.applied_audio.remove(id);
            playback.applied_video.remove(id);
            if let Some(track) = playback.tracks.remove(id) {
                track.set_enabled(false);
                if let MediaStreamTrack::Audio(audio) = track {
                    audio.set_volume(0.0);
                }
            }
        }
        if let Ok(mut screens) = self.screens.lock() {
            screens.remove(id);
        }
        if let Ok(mut activity) = self.activity.lock() {
            activity.tracks.remove(id);
        }
    }

    fn set_remote_muted(&self, id: &str, muted: bool) -> Result<(), String> {
        let mut playback = self.playback.lock().map_err(|_| "playback unavailable")?;
        let preference = playback
            .per_track
            .entry(id.to_owned())
            .or_insert(TrackPlayback {
                gain_percent: 100,
                muted: false,
            });
        preference.muted = muted;
        if let Some(track) = playback.tracks.get(id).cloned() {
            playback.apply_track(id, &track);
        }
        Ok(())
    }

    pub fn activate(&self) -> Result<(), String> {
        if !self.is_cancelled() {
            self.activated.store(true, Ordering::Release);
            self.enforce_local_audio()?;
        }
        Ok(())
    }

    /// Detach device publication during an explicit local microphone test.
    /// Muting/deafening remain owned by normal intent, restored on completion.
    pub fn suspend_for_mic_test(&self) -> Result<(), String> {
        self.update_local_audio(None, Some(true))
    }

    pub fn finish_mic_test(&self) -> Result<(), String> {
        self.update_local_audio(None, Some(false))
    }

    async fn cancelled(&self) {
        let mut receive = self.stop.subscribe();
        while !*receive.borrow() {
            if receive.changed().await.is_err() {
                break;
            }
        }
    }
}

impl NativeSession {
    pub async fn join(
        api: MediaApi,
        name: &str,
        intent: AudioIntent,
        input_guid: Option<&str>,
        output_guid: Option<&str>,
        control: &JoinControl,
        join_started_at: Option<u64>,
    ) -> Result<Self, VoiceError> {
        tokio::select! {
            biased;
            () = control.cancelled() => Err(VoiceError::Local("voice join cancelled".into())),
            result = Self::join_inner(api, name, intent, input_guid, output_guid, control, join_started_at) => result,
        }
    }

    async fn join_inner(
        api: MediaApi,
        name: &str,
        intent: AudioIntent,
        input_guid: Option<&str>,
        output_guid: Option<&str>,
        control: &JoinControl,
        join_started_at: Option<u64>,
    ) -> Result<Self, VoiceError> {
        let saved = {
            let intent = control
                .device_intent
                .lock()
                .map_err(|_| "device intent unavailable")?;
            let input = intent
                .input
                .clone()
                .unwrap_or(input_guid.map(str::to_owned));
            let output = intent
                .output
                .clone()
                .unwrap_or(output_guid.map(str::to_owned));
            (input, output)
        };
        let prepared_factory = prepare_saved_device_factory(saved.0.as_deref(), saved.1.as_deref())
            .map_err(VoiceError::Local)?;
        let joined: JoinResponse = match api
            .post(
                "join",
                None,
                json!({"name":name,"muted":intent.muted,"deafened":intent.deafened,"joinStartedAt":join_started_at}),
            )
            .await
        {
            Ok(joined) => joined,
            Err(error) => {
                if let Some(factory) = prepared_factory {
                    factory.release_platform_adm();
                }
                return Err(VoiceError::Media(error));
            }
        };
        control.issue(&joined.token);
        Self::from_join(
            prepared_factory,
            api,
            joined,
            intent,
            input_guid,
            output_guid,
            control,
        )
        .await
    }

    // Keep the issued capability available to callers that must await cleanup
    // even if device/signaling setup fails. Normal joins retain SetupGuard.
    async fn from_join(
        prepared_factory: Option<PeerConnectionFactory>,
        api: MediaApi,
        joined: JoinResponse,
        intent: AudioIntent,
        input_guid: Option<&str>,
        output_guid: Option<&str>,
        control: &JoinControl,
    ) -> Result<Self, VoiceError> {
        let factory = match prepared_factory {
            Some(factory) => factory,
            None => {
                let factory = PeerConnectionFactory::default();
                if !factory.acquire_platform_adm() {
                    detached_leave(api.clone(), joined.token);
                    return Err("native audio devices are unavailable".into());
                }
                factory
            }
        };
        let mut guard = SetupGuard {
            api: api.clone(),
            factory: factory.clone(),
            peer: None,
            token: joined.token.clone(),
            armed: true,
            silence_task: None,
            live_task: None,
            capture: None,
        };
        // Create and negotiate with closed local devices. Only the current
        // desktop attempt may activate them after gateway and roster readiness.
        factory.set_adm_playout_enabled(false);
        factory.set_adm_recording_enabled(false);
        let capture = MicTestControl::new();
        guard.capture = Some(capture.clone());
        let initial_input = control
            .device_intent
            .lock()
            .map_err(|_| "device intent unavailable")?
            .input
            .as_ref()
            .map(|route| route.as_deref())
            .unwrap_or(input_guid)
            .map(str::to_owned);
        let mut live_microphone =
            MicTest::start(capture.clone(), initial_input.as_deref(), None).await?;
        capture.require_fresh_on_reopen()?;
        {
            let intent = control
                .device_intent
                .lock()
                .map_err(|_| "device intent unavailable")?;
            let input = intent
                .input
                .as_ref()
                .map(|route| route.as_deref())
                .unwrap_or(input_guid);
            match input {
                Some(guid) => capture.select_input(guid)?,
                None if intent.input.is_some() => capture.select_default_input()?,
                None => {}
            }
            let output = intent
                .output
                .as_ref()
                .map(|route| route.as_deref())
                .unwrap_or(output_guid);
            match output {
                Some(guid) if !select_device(&factory, guid, false) => {
                    return Err("selected speaker is unavailable".into());
                }
                None if !factory.select_default_playout_device() => {
                    return Err("system default speaker is unavailable".into());
                }
                _ => {}
            }
            let mut current = control
                .capture
                .lock()
                .map_err(|_| "local capture unavailable")?;
            if control.is_cancelled() {
                return Err("voice join cancelled".into());
            }
            *current = Some(capture.clone());
        }
        let mut config = RtcConfiguration::default();
        // The wrapper defaults to GatherContinually, which never transitions to
        // Complete. GatherOnce keeps local ICE completion observable for tests;
        // production signaling sends the pending local SDP immediately, as web does.
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        config.ice_servers = joined
            .ice_servers
            .iter()
            .map(IceServer::rtc)
            .collect::<Result<_, _>>()?;
        let peer = factory
            .create_peer_connection(config)
            .map_err(|error| error.to_string())?;
        guard.peer = Some(peer.clone());
        let subscriptions = Arc::new(Mutex::new(BTreeMap::<String, String>::new()));
        let callback_subscriptions = subscriptions.clone();
        // on_track runs on WebRTC's signaling thread, which must never wait for the playback
        // lock: its holders call set_enabled on remote tracks, which WebRTC runs on that same
        // thread, so both would wait forever. Tracks start silent there and are added here, in order.
        let (arrived, mut arrivals) =
            tokio::sync::mpsc::unbounded_channel::<(String, MediaStreamTrack)>();
        let arrival_control = control.clone();
        tokio::spawn(async move {
            while let Some((track_id, track)) = arrivals.recv().await {
                let arrived = track.clone();
                let Some(live) = arrival_control.add_remote_track(track_id.clone(), track) else {
                    continue;
                };
                match arrived {
                    // Speaking rings follow microphones, never shared sound.
                    MediaStreamTrack::Audio(audio)
                        if arrival_control.track_kind(&track_id).as_deref()
                            != Some(SCREEN_AUDIO) =>
                    {
                        tokio::spawn(
                            arrival_control
                                .clone()
                                .meter_remote_track(track_id, audio, live),
                        );
                    }
                    MediaStreamTrack::Video(video) => {
                        tokio::spawn(
                            arrival_control
                                .clone()
                                .render_remote_video(track_id, video, live),
                        );
                    }
                    MediaStreamTrack::Audio(_) => {}
                }
            }
        });
        peer.on_track(Some(Box::new(move |event| {
            let Some(mid) = event.transceiver.mid() else {
                event.track.set_enabled(false);
                return;
            };
            let track_id = callback_subscriptions
                .lock()
                .ok()
                .and_then(|subscriptions| {
                    subscriptions
                        .iter()
                        .find_map(|(track, assigned)| (assigned == &mid).then(|| track.clone()))
                });
            event.track.set_enabled(false);
            if let MediaStreamTrack::Audio(audio) = &event.track {
                audio.set_volume(0.0);
            }
            if let Some(track_id) = track_id {
                let _ = arrived.send((track_id, event.track));
            }
        })));

        let processed_source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
        let audio = factory.create_audio_track("caper-microphone", processed_source.clone());
        audio.set_enabled(false);
        let silence_source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
        let silence = factory.create_audio_track("caper-silence", silence_source.clone());
        factory.set_adm_recording_enabled(false);
        let transceiver = peer
            .add_transceiver(
                silence.clone().into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["caper-audio".into()],
                    send_encodings: vec![],
                },
            )
            .map_err(|error| error.to_string())?;
        let opus = factory
            .get_rtp_sender_capabilities(MediaType::Audio)
            .codecs
            .into_iter()
            .filter(|codec| codec.mime_type.eq_ignore_ascii_case("audio/opus"))
            .collect();
        transceiver
            .set_codec_preferences(opus)
            .map_err(|error| error.to_string())?;
        let (sending_silence, mut silence_active) = watch::channel(true);
        let mut stopped = control.stop.subscribe();
        guard.silence_task = Some(tokio::spawn(async move {
            let zero = AudioFrame::new(48_000, 1, 480);
            loop {
                if *stopped.borrow() {
                    break;
                }
                if !*silence_active.borrow() {
                    tokio::select! {
                        biased;
                        _ = stopped.changed() => { if *stopped.borrow() { break; } },
                        res = silence_active.changed() => { if res.is_err() { break; } },
                    }
                    continue;
                }
                let mut tick = tokio::time::interval(Duration::from_millis(10));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        biased;
                        _ = stopped.changed() => { if *stopped.borrow() { return; } },
                        res = silence_active.changed() => {
                            if res.is_err() {
                                return;
                            }
                            if !*silence_active.borrow() {
                                break;
                            }
                        }
                        _ = tick.tick() => {
                            if silence_source.capture_frame(&zero).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        }));
        let mut capture_stopped = control.stop.subscribe();
        let processing = control.input_processing.clone();
        let processed = processed_source.clone();
        let capture_gate = capture.clone();
        let capture_control = control.clone();
        let local_activity = control.clone();
        let diagnostics = control.processing_diagnostics.clone();
        let initial_input_route = input_guid.map(str::to_owned);
        guard.live_task = Some(tokio::spawn(async move {
            let mut worker: Option<DenoiseWorker> = None;
            let mut active_epoch = None;
            let mut loudness = LoudnessWindow::default();
            loop {
                let gate = capture_gate.gate_notify().notified();
                tokio::pin!(gate);
                gate.as_mut().enable();
                // A request to resume an already used ADM is not a readable
                // generation. Retire its sender, receiver, decoder and input
                // factory before accepting another frame; no decoded packet
                // from the previous peer can enter the new stream.
                if let Some(requested) = capture_gate.requested_epoch()
                    && capture_gate.live_epoch().is_none()
                {
                    let input_route = match capture_control.device_intent.lock() {
                        Ok(intent) => intent.input.clone(),
                        Err(_) => break,
                    };
                    let selected_input = input_route.unwrap_or_else(|| initial_input_route.clone());
                    let rebound = tokio::select! {
                        biased;
                        _ = capture_stopped.changed() => break,
                        result = live_microphone.reconnect_live(requested, selected_input.as_deref()) => result,
                    };
                    if !matches!(rebound, Ok(true)) {
                        if rebound.is_err() {
                            if capture_gate.is_cancelled() {
                                break;
                            }
                            // The input did not open (busy, unplugged, none
                            // left). Close capture and tell the call, which
                            // tries the system default once and otherwise
                            // mutes, instead of looking unmuted while sending
                            // silence. The call stays connected.
                            if capture_gate.requested_epoch() == Some(requested) {
                                if capture_gate.set_live_recording(false).is_err() {
                                    break;
                                }
                                capture_control
                                    .capture_failed
                                    .store(true, Ordering::Release);
                            }
                        }
                        continue;
                    }
                }
                let epoch = capture_gate.live_epoch();
                if active_epoch != epoch {
                    live_microphone.reset_live_stream();
                    // Old recurrent state/OLA must not reach a reopened mic;
                    // reset in place so mute/unmute reuses the compiled ONNX session.
                    if let Some(active_worker) = worker.as_mut()
                        && active_worker.reset().await.is_err()
                    {
                        worker = None;
                    }
                    active_epoch = epoch;
                }
                if epoch.is_none() {
                    if capture_gate.is_cancelled() {
                        break;
                    }
                    if capture_gate.requested_epoch().is_some()
                        || capture_gate.live_epoch().is_some()
                    {
                        continue;
                    }
                    tokio::select! {
                        biased;
                        _ = capture_stopped.changed() => break,
                        () = &mut gate => continue,
                    }
                }
                if epoch.is_some() && worker.is_none() {
                    worker = DenoiseWorker::start().await.ok();
                    if worker.is_none() {
                        break;
                    }
                    if let Ok(mut snapshot) = diagnostics.lock() {
                        *snapshot = worker.as_ref().map(DenoiseWorker::diagnostics);
                    }
                    if capture_gate.live_epoch() != epoch {
                        continue;
                    }
                }
                if capture_gate.live_epoch() != epoch {
                    continue;
                }
                let frame = tokio::select! {
                    biased;
                    _ = capture_stopped.changed() => break,
                    () = &mut gate => continue,
                    frame = live_microphone.next_live_frame() => frame,
                };
                let Some(frame) = frame else {
                    break;
                };
                if capture_gate.live_epoch() != epoch || epoch.is_none() {
                    continue;
                }
                let settings = match processing.lock() {
                    Ok(settings) => *settings,
                    Err(_) => break,
                };
                if capture_gate.live_epoch() != epoch {
                    continue;
                }
                let Some(active_worker) = worker.as_mut() else {
                    break;
                };
                if publish_denoised_input(
                    &processed,
                    active_worker,
                    &frame,
                    settings,
                    &capture_gate,
                    epoch.unwrap(),
                    |pcm| {
                        if loudness.push(pcm) == Some(true) {
                            local_activity.record_loud(None);
                        }
                    },
                )
                .await
                .is_err()
                {
                    break;
                }
                if let Ok(mut snapshot) = diagnostics.lock() {
                    *snapshot = worker.as_ref().map(DenoiseWorker::diagnostics);
                }
            }
            capture_gate.cancel();
            if !*capture_stopped.borrow() {
                // A failed private capture peer cannot leave a seemingly live
                // publication behind while the user expects a microphone.
                capture_control.cancel();
            }
        }));
        {
            let intent = control
                .device_intent
                .lock()
                .map_err(|_| "device intent unavailable")?;
            let input = intent
                .input
                .as_ref()
                .map(|route| route.as_deref())
                .unwrap_or(input_guid);
            if let Some(guid) = input {
                capture.select_input(guid)?;
            } else if intent.input.is_some() {
                capture.select_default_input()?;
            }
            let output = intent
                .output
                .as_ref()
                .map(|route| route.as_deref())
                .unwrap_or(output_guid);
            if let Some(guid) = output {
                if !select_device(&factory, guid, false) {
                    return Err("selected speaker is unavailable".into());
                }
            } else if !factory.select_default_playout_device() {
                return Err("system default speaker is unavailable".into());
            }
            if let Ok(mut local) = control.local.lock() {
                *local = Some(LocalAudio {
                    factory: factory.clone(),
                    peer: peer.clone(),
                    sender: transceiver.sender(),
                    microphone: audio.clone().into(),
                    capture: capture.clone(),
                    source: processed_source,
                    silence: silence.into(),
                    on_microphone: false,
                    sending_silence,
                });
                if *control.stop.borrow() {
                    local.as_ref().unwrap().silence();
                }
            }
        }
        let offer = peer
            .create_offer(OfferOptions::default())
            .await
            .map_err(|error| error.to_string())?;
        peer.set_local_description(offer)
            .await
            .map_err(|error| error.to_string())?;
        let mid = transceiver
            .mid()
            .ok_or_else(|| "Couldn\u{2019}t connect to the call. Try again.".to_owned())?;
        let local = local_sdp(&peer)?;
        let response: SignalingResponse = api
            .post(
                "publish",
                Some(&joined.token),
                json!({"kind":"microphone","mid":mid,"sessionDescription":local}),
            )
            .await
            .map_err(VoiceError::Media)?;
        let answer = response
            .session_description
            .ok_or_else(|| "Couldn\u{2019}t connect to the call. Try again.".to_owned())?;
        peer.set_remote_description(answer.parse(SdpType::Answer)?)
            .await
            .map_err(|error| error.to_string())?;
        let published = Instant::now();
        let ice_connected = wait_for_connection(&peer).await?;
        let join_timing = Some(JoinTiming {
            published,
            connected: Instant::now(),
            ice_connected,
        });
        guard.armed = false;
        Ok(Self {
            api,
            local_control: control.clone(),
            silence_task: guard.silence_task.take().unwrap(),
            live_task: guard.live_task.take().unwrap(),
            factory,
            peer,
            token: joined.token,
            self_id: joined.id,
            microphone: audio.into(),
            subscriptions,
            state_sequence: 0,
            audio_intent: intent,
            turn: joined.turn,
            restart_sequence: 1,
            pending_restart: None,
            previous_stats: None,
            join_timing,
            checks: None,
            share_settings: joined.screen_share,
            watching: BTreeSet::new(),
            share: None,
        })
    }

    pub fn input_devices(&self) -> Vec<(String, String)> {
        (0..self.factory.recording_devices().max(0) as u16)
            .map(|index| {
                (
                    self.factory.recording_device_guid(index),
                    self.factory.recording_device_name(index),
                )
            })
            .collect()
    }

    pub fn output_devices(&self) -> Vec<(String, String)> {
        (0..self.factory.playout_devices().max(0) as u16)
            .map(|index| {
                (
                    self.factory.playout_device_guid(index),
                    self.factory.playout_device_name(index),
                )
            })
            .collect()
    }

    pub fn set_input_processing(&self, gain_percent: u16, strength: u8) -> Result<(), VoiceError> {
        self.local_control
            .set_input_processing(gain_percent, strength)
            .map_err(VoiceError::Local)
    }

    pub fn select_default_input(&self) -> Result<(), VoiceError> {
        self.local_control
            .select_default_input()
            .map_err(VoiceError::Local)
    }

    pub fn select_default_output(&self) -> Result<(), VoiceError> {
        self.local_control
            .select_default_output()
            .map_err(VoiceError::Local)
    }

    pub fn set_playback_preferences(
        &self,
        master_percent: u16,
        per_track: &BTreeMap<String, TrackPlayback>,
    ) -> Result<(), VoiceError> {
        self.local_control
            .set_playback_preferences(master_percent, per_track)
            .map_err(VoiceError::Local)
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
        matches!(
            self.peer.connection_state(),
            PeerConnectionState::Failed | PeerConnectionState::Closed
        )
    }

    pub fn turn_refresh_delay(&self) -> Option<Duration> {
        self.turn
            .as_ref()
            .map(|turn| Duration::from_millis(turn.refresh_after_ms.max(1_000)))
    }

    pub fn select_input(&self, guid: &str) -> Result<(), VoiceError> {
        self.local_control
            .select_input(guid)
            .map_err(VoiceError::Local)
    }

    pub fn select_output(&self, guid: &str) -> Result<(), VoiceError> {
        self.local_control
            .select_output(guid)
            .map_err(VoiceError::Local)
    }

    pub async fn set_muted(&mut self, muted: bool) -> Result<(), VoiceError> {
        self.audio_intent.set_muted(muted);
        // The UI already gated capture synchronously. Reapply its latest
        // intent, never overwrite a newer mute with an older queued command.
        self.local_control.enforce_local_audio()?;
        self.sync_state().await
    }

    pub async fn set_deafened(&mut self, deafened: bool) -> Result<(), VoiceError> {
        if deafened == self.audio_intent.deafened {
            return Ok(());
        }
        self.audio_intent.set_deafened(deafened);
        self.local_control.enforce_local_audio()?;
        self.sync_state().await
    }

    pub async fn renew_turn(&mut self) -> Result<Duration, VoiceError> {
        if self.pending_restart.is_some() {
            return self.finish_restart().await;
        }
        let current = self
            .turn
            .as_ref()
            .ok_or_else(|| "Couldn\u{2019}t reconnect the call.".to_owned())?
            .generation
            .clone();
        let credentials: TurnResponse = self
            .api
            .post("turn", Some(&self.token), json!({"generation":current}))
            .await
            .map_err(|error| self.fail_closed(error))?;
        if credentials.turn.generation == current {
            let delay = Duration::from_millis(credentials.turn.refresh_after_ms.max(1_000));
            self.turn = Some(credentials.turn);
            return Ok(delay);
        }

        let mut config = RtcConfiguration::default();
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        config.ice_servers = credentials
            .ice_servers
            .iter()
            .map(IceServer::rtc)
            .collect::<Result<_, _>>()?;
        self.peer
            .set_configuration(config)
            .map_err(|error| error.to_string())?;
        let offer = self
            .peer
            .create_offer(restart_offer_options(&self.peer))
            .await
            .map_err(|error| error.to_string())?;
        self.peer
            .set_local_description(offer)
            .await
            .map_err(|error| error.to_string())?;
        self.pending_restart = Some(PendingRestart {
            generation: credentials.turn,
            sequence: self.restart_sequence,
            offer: local_sdp(&self.peer)?,
            answer_applied: false,
        });
        self.finish_restart().await
    }

    async fn finish_restart(&mut self) -> Result<Duration, VoiceError> {
        let pending = self
            .pending_restart
            .as_ref()
            .ok_or("missing pending ICE restart")?;
        if !pending.answer_applied {
            // Retain the exact SDP bytes and sequence on timeout/lost answer.
            let response = pending
                .offer(&self.api, &self.token)
                .await
                .map_err(|error| self.fail_closed(error))?;
            let answer = response
                .session_description
                .ok_or_else(|| "Couldn\u{2019}t reconnect the call.".to_owned())?;
            self.peer
                .set_remote_description(answer.parse(SdpType::Answer)?)
                .await
                .map_err(|error| error.to_string())?;
            self.pending_restart.as_mut().unwrap().answer_applied = true;
        }
        // ACK is idempotent and retried independently, never by re-offering.
        self.pending_restart
            .as_ref()
            .unwrap()
            .ack(&self.api, &self.token)
            .await
            .map_err(|error| self.fail_closed(error))?;
        let generation = self.pending_restart.take().unwrap().generation;
        self.restart_sequence += 1;
        let delay = Duration::from_millis(generation.refresh_after_ms.max(1_000));
        self.turn = Some(generation);
        Ok(delay)
    }

    fn fail_closed(&mut self, error: MediaError) -> VoiceError {
        if !error.retryable() && !self.token.is_empty() {
            self.close_local();
            detached_leave(self.api.clone(), std::mem::take(&mut self.token));
        }
        VoiceError::Media(error)
    }

    async fn sync_state(&mut self) -> Result<(), VoiceError> {
        self.state_sequence += 1;
        self.api
            .post_empty(
                "state",
                &self.token,
                json!({
                    "muted":self.audio_intent.muted,
                    "deafened":self.audio_intent.deafened,
                    "sequence":self.state_sequence
                }),
            )
            .await
            .map_err(|error| self.fail_closed(error))
    }

    pub async fn snapshot(&mut self) -> Result<Snapshot, VoiceError> {
        self.snapshot_with_allowed(None).await
    }

    #[cfg(test)]
    async fn snapshot_owned(&mut self, allowed: &[&str]) -> Result<Snapshot, VoiceError> {
        self.snapshot_with_allowed(Some(allowed)).await
    }

    async fn snapshot_with_allowed(
        &mut self,
        allowed: Option<&[&str]>,
    ) -> Result<Snapshot, VoiceError> {
        let snapshot: Snapshot = self
            .api
            .post("snapshot", Some(&self.token), json!({}))
            .await
            .map_err(|error| self.fail_closed(error))?;
        if allowed.is_some_and(|allowed| {
            snapshot.participants.iter().any(|participant| {
                participant.id != self.self_id && !allowed.contains(&participant.id.as_str())
            })
        }) {
            return Err(VoiceError::Local(
                "unrelated voice participant present; aborting isolated test".into(),
            ));
        }
        // Install participant intent before subscribe can attach replacement
        // tracks; the UI receives Report::Roster only after reconciliation.
        self.local_control.reconcile_participants(&snapshot)?;
        // A share that ended is not watched again when its sharer shares later.
        self.watching.retain(|id| {
            snapshot
                .participants
                .iter()
                .any(|participant| &participant.id == id && participant.sharing())
        });
        let wanted = wanted_tracks(&snapshot, &self.self_id, &self.watching);
        let subscribed: Vec<_> = self
            .subscriptions
            .lock()
            .map_err(|_| "voice subscription state unavailable")?
            .keys()
            .cloned()
            .collect();
        // One track that fails for a moment must not skip the others or end the
        // call; the next poll (3 s, or sooner on a pushed snapshot) retries it.
        for track in subscribed {
            if !wanted.contains(&track)
                && let Err(error) = self.unsubscribe(&track).await
                && error.terminal()
            {
                return Err(error);
            }
        }
        for track in wanted {
            // Release the lock before subscribing: subscribe takes it again.
            let subscribed = self
                .subscriptions
                .lock()
                .map_err(|_| "voice subscription state unavailable")?
                .contains_key(&track);
            if !subscribed
                && let Err(error) = self.subscribe(&track).await
                && error.terminal()
            {
                return Err(error);
            }
        }
        Ok(snapshot)
    }

    /// What the call shares at, from the join; absent from APIs without
    /// screen sharing.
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

    /// Captures `source` at the call's cap, returning once it has a first
    /// picture to send. None when the desktop's picker was dismissed. Runs
    /// apart from the session, since a picker may stay open for a while.
    pub async fn capture_share(
        settings: ShareSettings,
        source: ShareSource,
        share_audio: bool,
        control: JoinControl,
    ) -> Result<Option<CapturedShare>, VoiceError> {
        let height = settings.max_height.max(2);
        let video = NativeVideoSource::new(
            VideoResolution {
                width: height * 16 / 9,
                height,
            },
            true,
        );
        let audio = if share_audio {
            let audio_source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 2, 0);
            let sink = audio_source.clone();
            AudioCapture::start(&source, move |samples, rate, channels| {
                let frame = AudioFrame {
                    data: std::borrow::Cow::Borrowed(samples),
                    sample_rate: rate,
                    num_channels: channels,
                    samples_per_channel: (samples.len() as u32) / channels,
                };
                let _ = sink.capture_frame_direct(&frame);
            })
            .map(|capture| (capture, audio_source))
        } else {
            None
        };
        let sink = VideoSink::Webrtc(video.clone());
        Ok(start_capture(settings, source, sink, &control)
            .await?
            .map(|capture| CapturedShare {
                capture,
                video,
                audio,
            }))
    }

    /// Publishes a captured share: adds send-only video (and optional audio)
    /// transceivers to the call's connection and sends `share`. Returns
    /// whether the published share carries sound. A refused share (limit,
    /// sharing off, no permission) is rolled back without touching the
    /// microphone.
    pub async fn publish_share(&mut self, captured: CapturedShare) -> Result<bool, VoiceError> {
        let settings = self
            .share_settings
            .filter(|settings| settings.max_shares > 0)
            .ok_or("Screen sharing is turned off.")?;
        if self.share.is_some() {
            return Ok(self.share.as_ref().is_some_and(|s| s._audio.is_some()));
        }
        let CapturedShare {
            capture,
            video,
            audio,
        } = captured;
        let track = self.factory.create_video_track("caper-screen", video);
        track.set_content_hint(VideoContentHint::Detailed);
        let transceiver = self
            .peer
            .add_transceiver(
                track.into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["caper-screen".into()],
                    send_encodings: vec![RtpEncodingParameters {
                        max_bitrate: Some(u64::from(settings.max_bitrate_kbps) * 1_000),
                        max_framerate: Some(f64::from(settings.max_frame_rate)),
                        scale_resolution_down_by: Some(1.0),
                        ..RtpEncodingParameters::default()
                    }],
                },
            )
            .map_err(|error| error.to_string())?;
        // Prefer keeping full resolution over frame rate so shared text stays
        // legible instead of dropping to blurry low-res frames.
        let sender = transceiver.sender();
        let mut params = sender.parameters();
        params.set_degradation_preference(DegradationPreference::MaintainResolution);
        let _ = sender.set_parameters(params);
        let mut transceivers = vec![transceiver.clone()];
        let (audio_capture, audio_transceiver) = match audio {
            Some((audio_capture, audio_source)) => {
                let audio_track = self
                    .factory
                    .create_audio_track("caper-screen-audio", audio_source);
                match self.peer.add_transceiver(
                    audio_track.into(),
                    RtpTransceiverInit {
                        direction: RtpTransceiverDirection::SendOnly,
                        stream_ids: vec!["caper-screen".into()],
                        send_encodings: vec![RtpEncodingParameters {
                            max_bitrate: Some(128_000),
                            ..RtpEncodingParameters::default()
                        }],
                    },
                ) {
                    Ok(tx) => {
                        transceivers.push(tx.clone());
                        (Some(audio_capture), Some(tx))
                    }
                    Err(_) => (None, None),
                }
            }
            None => (None, None),
        };
        let has_audio = audio_transceiver.is_some();
        let offered = async {
            let offer = self
                .peer
                .create_offer(OfferOptions::default())
                .await
                .map_err(|error| error.to_string())?;
            self.peer
                .set_local_description(offer)
                .await
                .map_err(|error| error.to_string())?;
            let mid = transceiver
                .mid()
                .ok_or("Couldn\u{2019}t start screen sharing. Try again.")?;
            let mut body = json!({
                "mid": mid,
                "sessionDescription": local_sdp(&self.peer)?,
            });
            if let Some(audio_tx) = &audio_transceiver {
                let audio_mid = audio_tx
                    .mid()
                    .ok_or("Couldn\u{2019}t start screen sharing. Try again.")?;
                body["audioMid"] = json!(audio_mid);
            }
            Ok::<_, String>(body)
        }
        .await;
        let body = match offered {
            Ok(body) => body,
            Err(detail) => {
                retire(&transceivers);
                self.local_control.clear_own_screen();
                return Err(VoiceError::Local(detail));
            }
        };
        let response: SignalingResponse =
            match self.api.post("share", Some(&self.token), body).await {
                Ok(response) => response,
                Err(error) => {
                    retire(&transceivers);
                    self.local_control.clear_own_screen();
                    // Roll the unanswered offer back without poisoning the
                    // peer connection.
                    if refused_before_provider(&error) {
                        if let Ok(rollback) = SessionDescription::parse("", SdpType::Rollback) {
                            let _ = self.peer.set_local_description(rollback).await;
                        }
                        return Err(VoiceError::Media(error));
                    }
                    return Err(self.fail_closed(error));
                }
            };
        let answered = match response.session_description {
            Some(answer) => match answer.parse(SdpType::Answer) {
                Ok(answer) => self
                    .peer
                    .set_remote_description(answer)
                    .await
                    .map_err(|error| error.to_string()),
                Err(error) => Err(error),
            },
            None => Err("Couldn\u{2019}t start screen sharing. Try again.".into()),
        };
        if let Err(detail) = answered {
            retire(&transceivers);
            self.local_control.clear_own_screen();
            return Err(VoiceError::Local(detail));
        }
        self.share = Some(OwnShare {
            capture,
            _audio: audio_capture,
            transceivers,
        });
        Ok(has_audio)
    }

    /// Stops your screen share (the server's too, even with nothing running
    /// here: a stop whose response was lost); the call and microphone carry
    /// on. A transient failure is left for the next roster to ask again.
    pub async fn stop_share(&mut self) -> Result<(), VoiceError> {
        if let Some(share) = self.share.take() {
            retire(&share.transceivers);
        }
        self.local_control.clear_own_screen();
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

    async fn subscribe(&mut self, track_id: &str) -> Result<(), VoiceError> {
        let response: SignalingResponse = match self
            .api
            .post("subscribe", Some(&self.token), json!({"trackId":track_id}))
            .await
        {
            Ok(response) => response,
            Err(error)
                if error.status == Some(404) && error.code.as_deref() == Some("track_gone") =>
            {
                return Ok(());
            }
            // Another negotiation (a TURN-renewal ICE restart, a pull in flight)
            // is pending on the server; try this track again on the next poll.
            Err(error) if error.status == Some(409) => return Ok(()),
            Err(error) => return Err(self.fail_closed(error)),
        };
        let mid = response
            .tracks
            .first()
            .map(|track| track.mid.clone())
            .ok_or_else(|| "Couldn\u{2019}t connect to the call. Try again.".to_owned())?;
        self.subscriptions
            .lock()
            .map_err(|_| "voice subscription state unavailable")?
            .insert(track_id.into(), mid);
        if let Some(offer) = response.session_description {
            self.peer
                .set_remote_description(offer.parse(SdpType::Offer)?)
                .await
                .map_err(|error| error.to_string())?;
            let answer = self
                .peer
                .create_answer(AnswerOptions::default())
                .await
                .map_err(|error| error.to_string())?;
            self.peer
                .set_local_description(answer)
                .await
                .map_err(|error| error.to_string())?;
            if let Err(error) = self
                .api
                .post_empty(
                    "negotiate",
                    &self.token,
                    json!({"sessionDescription":local_sdp(&self.peer)?}),
                )
                .await
            {
                if error.retryable() || error.status == Some(409) {
                    // Forget the pull so the next poll subscribes it again,
                    // instead of keeping a track that never plays.
                    self.subscriptions
                        .lock()
                        .map_err(|_| "voice subscription state unavailable")?
                        .remove(track_id);
                    if error.status == Some(409) {
                        return Ok(());
                    }
                }
                return Err(self.fail_closed(error));
            }
        } else if response.requires_immediate_renegotiation {
            return Err("Couldn\u{2019}t connect to the call. Try again.".into());
        }
        Ok(())
    }

    async fn unsubscribe(&mut self, track_id: &str) -> Result<(), VoiceError> {
        let mid = self
            .subscriptions
            .lock()
            .map_err(|_| "voice subscription state unavailable")?
            .get(track_id)
            .cloned();
        self.local_control.remove_remote_track(track_id);
        if let Some(mid) = mid {
            match self
                .api
                .post_empty("close", &self.token, json!({"mid":mid}))
                .await
            {
                Ok(()) => {}
                // Web closeMid: when a participant leaves, the server already
                // removed everyone's subscriptions to them, so close answers
                // 404. That is closed, not a reason to end this call.
                Err(error) if error.status == Some(404) => {}
                Err(error) => return Err(self.fail_closed(error)),
            }
            self.subscriptions
                .lock()
                .map_err(|_| "voice subscription state unavailable")?
                .remove(track_id);
        }
        Ok(())
    }

    pub fn set_remote_muted(&self, track_id: &str, muted: bool) -> Result<(), VoiceError> {
        self.local_control
            .set_remote_muted(track_id, muted)
            .map_err(VoiceError::Local)
    }

    pub async fn diagnostics(&mut self) -> Result<Diagnostics, VoiceError> {
        let report = self
            .peer
            .get_stats()
            .await
            .map_err(|error| error.to_string())?;
        let mut diagnostics = Diagnostics::default();
        let mut selected_local = None;
        let mut local_candidates = BTreeMap::new();
        for stat in report {
            match stat {
                RtcStats::InboundRtp(stat) => {
                    diagnostics.received_bytes += stat.inbound.bytes_received;
                    diagnostics.packets_lost += stat.received.packets_lost;
                    diagnostics.max_jitter_ms = diagnostics
                        .max_jitter_ms
                        .max(stat.received.jitter * 1_000.0);
                }
                RtcStats::OutboundRtp(stat) => {
                    diagnostics.sent_bytes += stat.sent.bytes_sent;
                }
                RtcStats::CandidatePair(stat) if stat.candidate_pair.nominated => {
                    // Unanswered checks before connecting show retransmission delay in setup.
                    if self.checks.is_none()
                        && stat.candidate_pair.state == Some(IceCandidatePairState::Succeeded)
                    {
                        self.checks = Some(format!(
                            "{} sent · {} answered",
                            stat.candidate_pair.requests_sent,
                            stat.candidate_pair.responses_received
                        ));
                    }
                    selected_local = Some(stat.candidate_pair.local_candidate_id);
                    diagnostics.round_trip_ms = diagnostics
                        .round_trip_ms
                        .max(stat.candidate_pair.current_round_trip_time * 1_000.0);
                }
                RtcStats::LocalCandidate(stat) => {
                    local_candidates.insert(stat.rtc.id, stat.local_candidate.candidate_type);
                }
                _ => {}
            }
        }
        diagnostics.route = selected_local
            .and_then(|id| local_candidates.remove(&id))
            .flatten()
            .map_or("unknown", |kind| {
                if kind == IceCandidateType::Relay {
                    "relay"
                } else {
                    "direct"
                }
            });
        let now = Instant::now();
        if let Some((sampled, received, sent)) = self.previous_stats {
            let seconds = now.duration_since(sampled).as_secs_f64();
            if seconds > 0.0 {
                diagnostics.receive_bitrate =
                    diagnostics.received_bytes.saturating_sub(received) as f64 * 8.0 / seconds;
                diagnostics.send_bitrate =
                    diagnostics.sent_bytes.saturating_sub(sent) as f64 * 8.0 / seconds;
            }
        }
        self.previous_stats = Some((now, diagnostics.received_bytes, diagnostics.sent_bytes));
        diagnostics.checks = self.checks.clone();
        Ok(diagnostics)
    }

    pub fn leave(mut self) {
        self.close_local();
        detached_leave(self.api.clone(), self.token.clone());
        self.token.clear();
    }

    fn close_local(&mut self) {
        self.share = None;
        self.local_control.clear_own_screen();
        self.local_control.cancel();
        self.silence_task.abort();
        self.live_task.abort();
        self.microphone.set_enabled(false);
        self.factory.set_adm_recording_enabled(false);
        self.factory.set_adm_playout_enabled(false);
        self.peer.close();
        self.factory.release_platform_adm();
    }
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        if !self.token.is_empty() {
            self.close_local();
            detached_leave(self.api.clone(), std::mem::take(&mut self.token));
        }
    }
}

fn restart_offer_options(peer: &PeerConnection) -> OfferOptions {
    // The binding maps false to legacy offerToReceiveAudio=0, which removes
    // receive directions. Keep existing receivers, but do not add an unused
    // receive MID when this participant only publishes.
    let receiving = |transceiver: &RtpTransceiver| {
        matches!(
            transceiver.direction(),
            RtpTransceiverDirection::RecvOnly | RtpTransceiverDirection::SendRecv
        )
    };
    let transceivers = peer.transceivers();
    OfferOptions {
        ice_restart: true,
        offer_to_receive_audio: transceivers.iter().any(receiving),
        // A watched screen's video keeps receiving too.
        offer_to_receive_video: transceivers.iter().any(|transceiver| {
            receiving(transceiver)
                && matches!(
                    transceiver.receiver().track(),
                    Some(MediaStreamTrack::Video(_))
                )
        }),
    }
}

/// Starts capturing `source` into `sink` at the call's cap, with the local
/// preview; returns once the first picture arrived. None when the desktop's
/// picker was dismissed.
async fn start_capture(
    settings: ShareSettings,
    source: ShareSource,
    sink: VideoSink,
    control: &JoinControl,
) -> Result<Option<Capture>, VoiceError> {
    let preview = Some(control.own_screen_sink());
    let height = settings.max_height.max(2);
    match Capture::start(source, sink, height, settings.max_frame_rate, preview).await {
        Ok(capture) => Ok(Some(capture)),
        Err(CaptureFailure::Cancelled) => {
            control.clear_own_screen();
            Ok(None)
        }
        Err(CaptureFailure::Failed(detail)) => {
            control.clear_own_screen();
            Err(VoiceError::Local(detail))
        }
    }
}

/// A `share` the API refused before reaching the provider (limit,
/// permission, or explicit draining): its offer was never answered, so it
/// rolls back without ending the call.
fn refused_before_provider(error: &MediaError) -> bool {
    error
        .status
        .is_some_and(|status| status < 500 && status != 408)
        || (error.status == Some(503) && error.code.as_deref() == Some("api_draining"))
}

/// Answers "Still sharing?": the share runs another check period.
async fn confirm_share(api: &MediaApi, token: &str) -> Result<(), VoiceError> {
    let mut attempt = 0u32;
    loop {
        match api.post_empty("share-confirm", token, json!({})).await {
            Ok(()) => return Ok(()),
            Err(error) if error.retryable() && attempt < 4 => {
                tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                attempt += 1;
            }
            Err(error) => return Err(VoiceError::Media(error)),
        }
    }
}

/// Tracks a call pulls: every microphone, plus the shares it is watching.
/// Kinds this client doesn't know are listed, never pulled.
fn wanted_tracks(
    snapshot: &Snapshot,
    self_id: &str,
    watching: &BTreeSet<String>,
) -> BTreeSet<String> {
    snapshot
        .participants
        .iter()
        .filter(|participant| participant.id != self_id)
        .flat_map(|participant| {
            let watched = watching.contains(&participant.id);
            participant.tracks.iter().filter(move |track| {
                track.kind == MICROPHONE
                    || (watched && (track.kind == SCREEN || track.kind == SCREEN_AUDIO))
            })
        })
        .map(|track| track.id.clone())
        .collect()
}

fn local_sdp(peer: &PeerConnection) -> Result<Sdp, String> {
    let description = peer
        .local_description()
        .ok_or_else(|| "Couldn\u{2019}t connect to the call. Try again.".to_owned())?;
    Ok(Sdp {
        kind: description.sdp_type().to_string(),
        sdp: description.to_string(),
    })
}

#[cfg(test)]
async fn wait_for_ice(peer: &PeerConnection) -> Result<(), String> {
    let deadline = Instant::now() + GATHER_TIMEOUT;
    while peer.ice_gathering_state() != libwebrtc::peer_connection::IceGatheringState::Complete {
        if Instant::now() >= deadline {
            return Err("native WebRTC ICE gathering timed out".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(())
}

/// Returns when ICE itself connected, if observed before the transport.
async fn wait_for_connection(peer: &PeerConnection) -> Result<Option<Instant>, String> {
    let deadline = Instant::now() + ICE_TIMEOUT;
    let notify = Arc::new(tokio::sync::Notify::new());
    let conn_notify = notify.clone();
    peer.on_connection_state_change(Some(Box::new(move |_| conn_notify.notify_one())));
    let ice_notify = notify.clone();
    peer.on_ice_connection_state_change(Some(Box::new(move |_| ice_notify.notify_one())));
    let mut ice_connected = None;
    let result = loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if ice_connected.is_none()
            && matches!(
                peer.ice_connection_state(),
                IceConnectionState::Connected | IceConnectionState::Completed
            )
        {
            ice_connected = Some(Instant::now());
        }
        match peer.connection_state() {
            PeerConnectionState::Connected => break Ok(ice_connected),
            PeerConnectionState::Failed | PeerConnectionState::Closed => {
                break Err("Couldn\u{2019}t connect to the call. Check your connection.".into());
            }
            _ => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break Err(
                        "Couldn\u{2019}t connect to the call. Check your connection.".into(),
                    );
                }
                let _ = tokio::time::timeout(remaining, notified).await;
            }
        }
    };
    peer.on_connection_state_change(None);
    peer.on_ice_connection_state_change(None);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn loudness_uses_web_rms_threshold_over_32_ms_windows() {
        // 0.004 RMS is about 131 in i16 PCM; a constant signal's RMS is itself.
        let mut window = LoudnessWindow::default();
        assert_eq!(window.push(&[200; 1_535]), None, "window still open");
        assert_eq!(window.push(&[200]), Some(true));
        assert_eq!(window.push(&[120; 1_536]), Some(false), "below -48 dBFS");
        assert_eq!(window.push(&[132; 1_536]), Some(true));
        // One short click in otherwise silent 32 ms stays below the cutoff.
        let mut click = vec![0; 1_536];
        click[..8].fill(1_000);
        assert_eq!(window.push(&click), Some(false));
        let mut two = vec![0; 1_536];
        two.extend(std::iter::repeat_n(-400, 1_536));
        assert_eq!(window.push(&two), Some(true), "any loud window counts");
    }

    #[test]
    fn calls_pull_every_microphone_and_only_watched_shares() {
        let snapshot: Snapshot = serde_json::from_value(json!({"participants": [
            {"id": "me", "name": "Me", "muted": false, "deafened": false, "tracks": [
                {"id": "my-mic", "kind": "microphone"}, {"id": "my-screen", "kind": "screen"}]},
            {"id": "ana", "name": "Ana", "muted": false, "deafened": false, "tracks": [
                {"id": "ana-mic", "kind": "microphone"}, {"id": "ana-screen", "kind": "screen"},
                {"id": "ana-sound", "kind": "screenAudio"}, {"id": "ana-new", "kind": "hologram"}]},
            {"id": "sam", "name": "Sam", "muted": false, "deafened": false, "tracks": [
                {"id": "sam-mic", "kind": "microphone"}, {"id": "sam-screen", "kind": "screen"}]}
        ]}))
        .unwrap();
        assert!(snapshot.participants[1].sharing());
        let pulled = |watching: &[&str]| {
            let watching = watching.iter().map(|id| (*id).to_owned()).collect();
            wanted_tracks(&snapshot, "me", &watching)
                .into_iter()
                .collect::<Vec<_>>()
        };
        assert_eq!(pulled(&[]), ["ana-mic", "sam-mic"]);
        assert_eq!(
            pulled(&["ana", "me"]),
            ["ana-mic", "ana-screen", "ana-sound", "sam-mic"],
            "a watched share brings its sound; unknown kinds and your own stay unpulled"
        );
    }

    #[tokio::test]
    async fn retire_clears_sender_track_without_crashing() {
        let factory = PeerConnectionFactory::default();
        let peer = factory
            .create_peer_connection(RtcConfiguration::default())
            .expect("peer");
        let video = NativeVideoSource::new(
            VideoResolution {
                width: 640,
                height: 360,
            },
            true,
        );
        let track = factory.create_video_track("caper-screen", video);
        let transceiver = peer
            .add_transceiver(
                track.into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["caper-screen".into()],
                    send_encodings: vec![],
                },
            )
            .expect("transceiver");
        assert!(transceiver.sender().track().is_some());
        retire(std::slice::from_ref(&transceiver));
        assert!(transceiver.sender().track().is_none());
        assert_eq!(transceiver.direction(), RtpTransceiverDirection::Inactive);
        peer.close();
    }

    #[test]
    fn voice_activity_maps_current_tracks_to_owners_only() {
        let control = JoinControl::new();
        control.record_loud(None);
        control.record_loud(Some("track-a"));
        control.record_loud(Some("track-gone"));
        {
            let mut playback = control.playback.lock().unwrap();
            playback
                .track_owners
                .insert("track-a".into(), "participant-a".into());
            playback
                .track_owners
                .insert("track-gone".into(), "participant-b".into());
            let factory = PeerConnectionFactory::default();
            let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
            playback.tracks.insert(
                "track-a".into(),
                factory.create_audio_track("a", source).into(),
            );
        }
        let activity = control.voice_activity();
        assert!(activity.local.is_some());
        assert_eq!(
            activity.participants.keys().collect::<Vec<_>>(),
            ["participant-a"],
            "unsubscribed tracks cannot keep a participant speaking"
        );
    }

    #[test]
    fn participant_intent_precedes_replacement_track_and_cancel_silences_late_callbacks() {
        let factory = PeerConnectionFactory::default();
        let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
        let first: MediaStreamTrack = factory.create_audio_track("first", source.clone()).into();
        let replacement: MediaStreamTrack =
            factory.create_audio_track("replacement", source).into();
        let control = JoinControl::new();
        let mut per_participant = BTreeMap::new();
        per_participant.insert(
            "p1".into(),
            TrackPlayback {
                gain_percent: 75,
                muted: true,
            },
        );
        control
            .set_participant_playback_preferences(180, &per_participant)
            .unwrap();
        let snapshot = Snapshot {
            participants: vec![Participant {
                id: "p1".into(),
                avatar_id: None,
                avatar_asset: None,
                avatar_url: None,
                name: "Test fixture".into(),
                muted: false,
                deafened: false,
                tracks: vec![Track {
                    id: "old".into(),
                    kind: "microphone".into(),
                }],
            }],
            revision: None,
            session_started_at: None,
        };
        control.reconcile_participants(&snapshot).unwrap();
        control.activate().unwrap();
        let _ = control.add_remote_track("old".into(), first.clone());
        assert!(!first.enabled());
        let mut next = snapshot;
        next.participants[0].tracks[0].id = "new".into();
        control.reconcile_participants(&next).unwrap();
        assert!(
            !first.enabled(),
            "departed track must stay silent before HTTP close"
        );
        assert!(!control.playback.lock().unwrap().tracks.contains_key("old"));
        // The old MID can still resolve in the callback while HTTP close is
        // pending. Even after the participant unmutes, the old track may not
        // be resurrected at default gain or retained as an active track.
        per_participant.get_mut("p1").unwrap().muted = false;
        control
            .set_participant_playback_preferences(180, &per_participant)
            .unwrap();
        let departed: MediaStreamTrack = factory.create_device_audio_track("departed").into();
        let _ = control.add_remote_track("old".into(), departed.clone());
        assert!(
            !departed.enabled(),
            "late departed callback must stay silent"
        );
        assert!(!control.playback.lock().unwrap().tracks.contains_key("old"));
        per_participant.get_mut("p1").unwrap().muted = true;
        control
            .set_participant_playback_preferences(180, &per_participant)
            .unwrap();
        let _ = control.add_remote_track("new".into(), replacement.clone());
        assert!(
            !replacement.enabled(),
            "new track must inherit mute before UI roster update"
        );
        per_participant.get_mut("p1").unwrap().muted = false;
        control
            .set_participant_playback_preferences(180, &per_participant)
            .unwrap();
        assert!(replacement.enabled());
        assert_eq!(
            control.playback.lock().unwrap().effective_volume("new"),
            1.35
        );
        control.set_local_audio(false, true).unwrap();
        assert!(!replacement.enabled(), "deafen silences immediately");
        control.cancel();
        control.set_local_audio(false, false).unwrap();
        assert!(
            !replacement.enabled(),
            "post-cancel intent cannot reopen playback"
        );
        let late: MediaStreamTrack = factory.create_device_audio_track("late").into();
        let _ = control.add_remote_track("new".into(), late.clone());
        assert!(
            !late.enabled(),
            "late callback after cancel must remain silent"
        );
        assert!(
            control
                .set_participant_playback_preferences(201, &per_participant)
                .is_err()
        );
        assert_eq!(control.playback.lock().unwrap().master_percent, 180);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "isolated private PulseAudio null device required"]
    fn prejoin_enumeration_does_not_touch_existing_factory_or_start_capture() {
        assert!(
            std::env::var("PULSE_SERVER")
                .is_ok_and(|server| server.starts_with("unix:/tmp/caper-voice-silent-"))
        );
        let active = PeerConnectionFactory::default();
        assert!(active.acquire_platform_adm());
        active.set_adm_recording_enabled(false);
        active.set_adm_playout_enabled(false);
        let reference_count = active.platform_adm_ref_count();
        let devices = enumerate_audio_devices().unwrap();
        assert!(devices.inputs.iter().any(|device| {
            device
                .name
                .to_ascii_lowercase()
                .contains("caper_silent_sink")
        }));
        assert!(devices.outputs.iter().any(|device| {
            device
                .name
                .to_ascii_lowercase()
                .contains("caper_silent_sink")
        }));
        assert!(!select_device(&active, "not-a-device", true));
        assert!(!select_device(&active, "not-a-device", false));
        assert_eq!(active.platform_adm_ref_count(), reference_count);
        assert!(!active.adm_recording_enabled());
        assert!(!active.adm_playout_enabled());
        active.release_platform_adm();
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires isolated private PulseAudio server with two null sinks"]
    async fn default_device_reset_routes_to_new_system_default() {
        assert_eq!(
            std::env::var("PULSE_SERVER").as_deref(),
            Ok("unix:/tmp/caper-voice-silent-parity/native")
        );
        let pactl = |args: &[&str]| {
            let result = std::process::Command::new("pactl")
                .args(args)
                .output()
                .unwrap();
            assert!(result.status.success(), "private PulseAudio command failed");
            String::from_utf8(result.stdout).unwrap()
        };
        let devices = enumerate_audio_devices().unwrap();
        assert!(
            devices
                .inputs
                .iter()
                .any(|d| d.name.contains("caper_silent_sink"))
        );
        let capture_control = MicTestControl::new();
        let mut capture = MicTest::start(capture_control.clone(), None, None)
            .await
            .unwrap();
        let route = JoinControl::new();
        *route.capture.lock().unwrap() = Some(capture_control.clone());
        capture_control.set_live_recording(true).unwrap();
        let first_index = pactl(&["list", "short", "sources"])
            .lines()
            .find(|line| line.contains("caper_silent_sink.monitor"))
            .unwrap()
            .split('\t')
            .next()
            .unwrap()
            .to_owned();
        assert!(
            pactl(&["list", "short", "source-outputs"])
                .lines()
                .any(|line| line.split('\t').nth(1) == Some(first_index.as_str()))
        );
        let _ = pactl(&["set-default-source", "caper_second_sink.monitor"]);
        let _ = pactl(&["set-default-sink", "caper_second_sink"]);
        route.select_default_input().unwrap();
        assert!(
            enumerate_audio_devices()
                .unwrap()
                .inputs
                .iter()
                .any(|d| d.name.contains("caper_second_sink")),
            "system default recording device did not refresh"
        );
        capture_control.set_live_recording(false).unwrap();
        let fixture = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i",
                "flite=text=Caper private voice verification testing natural microphone capture with several syllables and changing cadence on an isolated null device",
                "-t", "5", "-af", "apad", "-f", "s16le", "-ar", "48000", "-ac", "1", "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(fixture.status.success());
        let mut playback = std::process::Command::new("pacat")
            .env("PULSE_SERVER", "unix:/tmp/caper-voice-silent-parity/native")
            .args([
                "--playback",
                "--device=caper_second_sink",
                "--raw",
                "--rate=48000",
                "--channels=1",
                "--format=s16le",
            ])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut writer = playback.stdin.take().unwrap();
        let feeder = std::thread::spawn(move || {
            use std::io::Write;
            // Give ADM time to start its monitor source before the synthetic
            // speech is injected into the otherwise silent private sink.
            std::thread::sleep(Duration::from_millis(350));
            writer.write_all(&fixture.stdout).unwrap();
        });
        let (recorded, sources) = tokio::join!(capture.record_with_processing(175, 0), async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let sources = pactl(&["list", "short", "source-outputs"]);
            capture_control.finish_recording();
            sources
        });
        let recorded = recorded.unwrap();
        assert_eq!(
            recorded.enhanced, recorded.natural,
            "strength zero is exactly natural gain + denoise without contour"
        );
        let captured = recorded.raw_fixture.clone();
        let peak = captured.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        feeder.join().unwrap();
        assert!(playback.wait().unwrap().success());
        assert!(
            peak > 500,
            "private speech fixture did not reach decoded capture"
        );
        assert!(
            recorded.natural.iter().any(|sample| *sample != 0),
            "denoiser suppressed every speech sample"
        );
        // Feed the actual decoded ADM sample into the same processed source
        // used for publication, then inspect a second local peer's decoded PCM.
        let publisher_factory = PeerConnectionFactory::default();
        let listener_factory = PeerConnectionFactory::default();
        let mut config = RtcConfiguration::default();
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        let publisher = publisher_factory
            .create_peer_connection(config.clone())
            .unwrap();
        let listener = listener_factory.create_peer_connection(config).unwrap();
        let (track_tx, mut track_rx) = tokio::sync::mpsc::unbounded_channel();
        listener.on_track(Some(Box::new(move |event| {
            let _ = track_tx.send(event.track);
        })));
        let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
        let audio = publisher_factory.create_audio_track("private-processed-input", source.clone());
        let transceiver = publisher
            .add_transceiver(
                audio.clone().into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["private-test".into()],
                    send_encodings: vec![],
                },
            )
            .unwrap();
        let offer = publisher
            .create_offer(OfferOptions::default())
            .await
            .unwrap();
        publisher.set_local_description(offer).await.unwrap();
        listener
            .set_remote_description(
                local_sdp(&publisher)
                    .unwrap()
                    .parse(SdpType::Offer)
                    .unwrap(),
            )
            .await
            .unwrap();
        let answer = listener
            .create_answer(AnswerOptions::default())
            .await
            .unwrap();
        listener.set_local_description(answer).await.unwrap();
        wait_for_ice(&listener).await.unwrap();
        publisher
            .set_remote_description(
                local_sdp(&listener)
                    .unwrap()
                    .parse(SdpType::Answer)
                    .unwrap(),
            )
            .await
            .unwrap();
        wait_for_connection(&publisher).await.unwrap();
        let MediaStreamTrack::Audio(track) =
            tokio::time::timeout(Duration::from_secs(2), track_rx.recv())
                .await
                .unwrap()
                .unwrap()
        else {
            panic!("local audio track");
        };
        let mut received =
            libwebrtc::audio_stream::native::NativeAudioStream::new(track, 48_000, 1);
        let mut processor = DenoiseWorker::start().await.unwrap();
        let speech = captured
            .as_chunks::<480>()
            .0
            .iter()
            .position(|frame| frame.iter().any(|v| v.unsigned_abs() > 500))
            .unwrap();
        let mut reference_processor = ProcessedVoice::new();
        let mut processed_peak = 0;
        for frame in captured[speech * 480..]
            .as_chunks::<480>()
            .0
            .iter()
            .take(100)
        {
            let (_, enhanced) = reference_processor
                .process(
                    frame,
                    InputProcessing {
                        gain_percent: 175,
                        strength: 0,
                    },
                )
                .unwrap();
            processed_peak =
                processed_peak.max(enhanced.iter().map(|v| v.unsigned_abs()).max().unwrap());
        }
        assert!(
            processed_peak > 500,
            "speech-like fixture did not survive native denoise"
        );
        route.set_input_processing(175, 0).unwrap();
        capture_control.set_live_recording(true).unwrap();
        let epoch = capture_control.live_epoch().unwrap();
        for frame in captured[speech * 480..]
            .as_chunks::<480>()
            .0
            .iter()
            .take(100)
        {
            let input = AudioFrame {
                data: frame.to_vec().into(),
                sample_rate: 48_000,
                num_channels: 1,
                samples_per_channel: 480,
            };
            let settings = *route.input_processing.lock().unwrap();
            publish_denoised_input(
                &source,
                &mut processor,
                &input,
                settings,
                &capture_control,
                epoch,
                |_| {},
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut outbound_peak = 0;
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && outbound_peak <= 500 {
            let frame = tokio::time::timeout(Duration::from_secs(2), received.next_frame())
                .await
                .unwrap()
                .unwrap();
            outbound_peak = outbound_peak.max(
                frame
                    .data
                    .iter()
                    .map(|v| v.unsigned_abs())
                    .max()
                    .unwrap_or(0),
            );
        }
        assert!(
            outbound_peak > 500,
            "captured speech was lost before local processed publication"
        );
        let silence_source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
        let silence =
            publisher_factory.create_audio_track("private-muted-silence", silence_source.clone());
        let (sending_silence, _) = watch::channel(false);
        *route.local.lock().unwrap() = Some(LocalAudio {
            factory: publisher_factory.clone(),
            peer: publisher.clone(),
            sender: transceiver.sender(),
            microphone: audio.into(),
            capture: capture_control.clone(),
            source: source.clone(),
            silence: silence.into(),
            on_microphone: true,
            sending_silence,
        });
        route.set_local_audio(true, false).unwrap();
        assert!(!capture_control.live_recording_enabled());
        let zero = AudioFrame::new(48_000, 1, 480);
        for _ in 0..80 {
            silence_source.capture_frame(&zero).await.unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut quiet = false;
        for _ in 0..100 {
            let frame = tokio::time::timeout(Duration::from_secs(2), received.next_frame())
                .await
                .unwrap()
                .unwrap();
            if frame
                .data
                .iter()
                .all(|v| v.unsigned_abs() < outbound_peak / 4)
            {
                quiet = true;
            }
        }
        assert!(quiet, "mute must silence the local published receiver");
        publisher.close();
        listener.close();
        let second_index = pactl(&["list", "short", "sources"])
            .lines()
            .find(|line| line.contains("caper_second_sink.monitor"))
            .unwrap()
            .split('\t')
            .next()
            .unwrap()
            .to_owned();
        assert!(
            sources
                .lines()
                .any(|line| line.split('\t').nth(1) == Some(second_index.as_str())),
            "reset did not route recording to new system default; source outputs: {sources:?}"
        );
        assert!(
            pactl(&["list", "short", "source-outputs"]).is_empty(),
            "stopped microphone test kept device capture open"
        );
        capture_control.set_live_recording(true).unwrap();
        assert!(route.select_input("missing-private-device").is_err());
        assert!(
            !route.is_cancelled(),
            "the previous default route is available"
        );
        assert!(
            !capture_control.live_recording_enabled(),
            "a failed switch must preserve the previous published mute intent"
        );
        assert!(pactl(&["list", "short", "source-outputs"]).is_empty());
        capture_control.cancel();
        let _ = pactl(&["set-default-source", "caper_silent_sink.monitor"]);
        let _ = pactl(&["set-default-sink", "caper_silent_sink"]);
    }

    #[test]
    fn blocked_join_device_intent_is_synchronous_and_cancelled_intent_stays_closed() {
        let control = JoinControl::new();
        control.select_input("prejoin-mic").unwrap();
        control.select_output("prejoin-speaker").unwrap();
        assert_eq!(
            control.device_intent.lock().unwrap().input,
            Some(Some("prejoin-mic".into()))
        );
        assert_eq!(
            control.device_intent.lock().unwrap().output,
            Some(Some("prejoin-speaker".into()))
        );
        control.select_default_input().unwrap();
        control.select_default_output().unwrap();
        assert_eq!(
            *control.device_intent.lock().unwrap(),
            DeviceIntent {
                input: Some(None),
                output: Some(None)
            }
        );
        control.cancel();
        assert!(control.select_input("stale-mic").is_err());
        assert_eq!(
            *control.device_intent.lock().unwrap(),
            DeviceIntent {
                input: Some(None),
                output: Some(None)
            }
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "isolated private PulseAudio null device required; no public SFU"]
    async fn local_muted_adm_packet_diagnostic() {
        assert_eq!(std::env::var("CAPER_SILENT_ADM_TEST").as_deref(), Ok("1"));
        assert!(
            std::env::var("PULSE_SERVER")
                .is_ok_and(|server| server.starts_with("unix:/tmp/caper-voice-silent-"))
        );
        let factory = PeerConnectionFactory::default();
        assert!(factory.acquire_platform_adm());
        let index = (0..factory.recording_devices().max(0) as u16)
            .find(|index| {
                factory
                    .recording_device_name(*index)
                    .to_ascii_lowercase()
                    .contains("caper_silent_sink")
            })
            .expect("private null source unavailable");
        assert!(factory.set_recording_device_by_guid(&factory.recording_device_guid(index)));
        factory.set_adm_recording_enabled(false);
        factory.set_adm_playout_enabled(false);
        let mut config = RtcConfiguration::default();
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        let sender = factory.create_peer_connection(config.clone()).unwrap();
        let receiver = factory.create_peer_connection(config).unwrap();
        let track = factory.create_device_audio_track("silent-local");
        track.set_enabled(false);
        let transceiver = sender
            .add_transceiver(
                track.clone().into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["silent-local".into()],
                    send_encodings: vec![],
                },
            )
            .unwrap();
        let (to_sender, mut sender_candidates) = tokio::sync::mpsc::unbounded_channel();
        let (to_receiver, mut receiver_candidates) = tokio::sync::mpsc::unbounded_channel();
        sender.on_ice_candidate(Some(Box::new(move |candidate| {
            let _ = to_receiver.send(candidate);
        })));
        receiver.on_ice_candidate(Some(Box::new(move |candidate| {
            let _ = to_sender.send(candidate);
        })));
        let offer = sender.create_offer(OfferOptions::default()).await.unwrap();
        sender.set_local_description(offer.clone()).await.unwrap();
        receiver.set_remote_description(offer).await.unwrap();
        let answer = receiver
            .create_answer(AnswerOptions::default())
            .await
            .unwrap();
        receiver
            .set_local_description(answer.clone())
            .await
            .unwrap();
        sender.set_remote_description(answer).await.unwrap();
        let connected = tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                if sender.connection_state() == PeerConnectionState::Connected { break; }
                tokio::select! {
                    Some(candidate) = sender_candidates.recv() => sender.add_ice_candidate(candidate).await.unwrap(),
                    Some(candidate) = receiver_candidates.recv() => receiver.add_ice_candidate(candidate).await.unwrap(),
                    _ = tokio::time::sleep(Duration::from_millis(50)) => {},
                }
            }
        }).await;
        assert!(
            connected.is_ok(),
            "isolated local peer pair did not connect"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
        let disabled = outbound_bytes(&sender).await;
        factory.set_adm_recording_enabled(true);
        tokio::time::sleep(Duration::from_secs(2)).await;
        let enabled = outbound_bytes(&sender).await;
        track.set_enabled(true);
        tokio::time::sleep(Duration::from_secs(2)).await;
        let active = outbound_bytes(&sender).await;
        track.set_enabled(false);
        factory.set_adm_recording_enabled(false);
        let silence_source = libwebrtc::audio_source::native::NativeAudioSource::new(
            libwebrtc::audio_source::AudioSourceOptions::default(),
            48_000,
            1,
            0,
        );
        let silent = factory.create_audio_track("local-zero-pcm", silence_source.clone());
        transceiver
            .sender()
            .set_track(Some(silent.clone().into()))
            .unwrap();
        let zero = libwebrtc::audio_frame::AudioFrame::new(48_000, 1, 480);
        for _ in 0..200 {
            silence_source.capture_frame(&zero).await.unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let synthetic = outbound_bytes(&sender).await;
        assert_eq!(disabled, 0);
        assert_eq!(enabled, 0);
        assert!(active > enabled);
        assert!(synthetic > active);
        let control = JoinControl::new();
        let capture = MicTestControl::new();
        let _live = MicTest::start(capture.clone(), None, None).await.unwrap();
        let (sending_silence, _) = watch::channel(true);
        *control.local.lock().unwrap() = Some(LocalAudio {
            factory: factory.clone(),
            peer: sender.clone(),
            sender: transceiver.sender(),
            microphone: track.clone().into(),
            capture,
            source: silence_source,
            silence: silent.into(),
            on_microphone: false,
            sending_silence,
        });
        control.set_local_audio(false, false).unwrap();
        assert!(
            !track.enabled(),
            "pre-ready device capture must stay closed"
        );
        control.activate().unwrap();
        assert!(
            track.enabled(),
            "ready unmuted peer must enable device capture"
        );
        control.suspend_for_mic_test().unwrap();
        assert!(
            !track.enabled(),
            "local test detaches publication immediately"
        );
        control.set_local_audio(true, false).unwrap();
        control.finish_mic_test().unwrap();
        assert!(
            !track.enabled(),
            "test completion must preserve newer mute intent"
        );
        control.set_local_audio(false, false).unwrap();
        assert!(
            track.enabled(),
            "later unmute reopens only the current call"
        );
        control.set_local_audio(true, false).unwrap();
        assert!(!track.enabled(), "muting must stop device capture");
        control.cancel();
        control.set_local_audio(false, false).unwrap();
        control.activate().unwrap();
        assert!(
            !track.enabled(),
            "cancelled peer must not reopen device capture"
        );
        receiver.close();
        factory.release_platform_adm();
        eprintln!(
            "local outbound RTP bytes: ADM disabled+track disabled={disabled}, ADM enabled+track disabled={enabled}, virtual input+track enabled={active}, synthetic zero PCM={synthetic}"
        );
    }

    #[cfg(target_os = "linux")]
    async fn outbound_bytes(peer: &PeerConnection) -> u64 {
        peer.get_stats()
            .await
            .unwrap()
            .into_iter()
            .filter_map(|stat| match stat {
                RtcStats::OutboundRtp(stat) => Some(stat.sent.bytes_sent),
                _ => None,
            })
            .sum()
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "opt-in public General smoke; requires isolated silent PulseAudio devices"]
    async fn silent_public_sfu_two_native_sessions() {
        assert_eq!(std::env::var("CAPER_SILENT_SFU_SMOKE").as_deref(), Ok("1"));
        assert!(
            std::env::var("PULSE_SERVER")
                .is_ok_and(|server| server.starts_with("unix:/tmp/caper-voice-silent-"))
        );
        let factory = PeerConnectionFactory::default();
        assert!(factory.acquire_platform_adm());
        let input = (0..factory.recording_devices().max(0) as u16)
            .find(|index| {
                factory
                    .recording_device_name(*index)
                    .to_ascii_lowercase()
                    .contains("caper_silent_sink")
            })
            .map(|index| factory.recording_device_guid(index))
            .expect("isolated silent input unavailable; abort without joining");
        let output = (0..factory.playout_devices().max(0) as u16)
            .find(|index| {
                factory
                    .playout_device_name(*index)
                    .to_ascii_lowercase()
                    .contains("caper_silent_sink")
            })
            .map(|index| factory.playout_device_guid(index))
            .expect("isolated null output unavailable; abort without joining");
        factory.release_platform_adm();

        let work = async {
            let base = Url::parse("https://caper.chat/").unwrap();
            let api = MediaApi::new(&base, None, None).unwrap();
            let first_control = JoinControl::new();
            first_control.set_local_audio(false, false).unwrap();
            let mut first = NativeSession::join(
                api.clone(),
                "Caper Silent Verification A",
                AudioIntent::default(),
                Some(&input),
                Some(&output),
                &first_control,
                None,
            )
            .await
            .expect("first silent join/publish/transport");
            first
                .snapshot_owned(&[])
                .await
                .expect("abort before subscribing to any unrelated participant");
            first_control
                .activate()
                .expect("activate isolated virtual source");
            let second_control = JoinControl::new();
            second_control.set_local_audio(false, false).unwrap();
            let mut second = NativeSession::join(
                api,
                "Caper Silent Verification B",
                AudioIntent::default(),
                Some(&input),
                Some(&output),
                &second_control,
                None,
            )
            .await
            .expect("second silent join/publish/transport");
            second
                .snapshot_owned(&[&first.self_id])
                .await
                .expect("abort before subscribing to any unrelated participant");
            second_control
                .activate()
                .expect("activate isolated virtual source");
            let a = first
                .snapshot_owned(&[&second.self_id])
                .await
                .expect("first subscriber must reconcile once");
            let b = second
                .snapshot_owned(&[&first.self_id])
                .await
                .expect("second subscriber must reconcile once");
            let subscribed = a
                .participants
                .iter()
                .any(|p| p.id == second.self_id && !p.tracks.is_empty())
                && b.participants
                    .iter()
                    .any(|p| p.id == first.self_id && !p.tracks.is_empty())
                && !first.subscriptions.lock().unwrap().is_empty()
                && !second.subscriptions.lock().unwrap().is_empty();
            assert!(subscribed, "both isolated peers must subscribe");
            // A successful offer/answer exchange is not proof of media delivery.
            // Wait for packets in BOTH directions, checking the owned-only roster
            // on each sample. Never retry a failed join or subscription here.
            let deadline = Instant::now() + Duration::from_secs(10);
            let (first_stats, second_stats) = loop {
                first
                    .snapshot_owned(&[&second.self_id])
                    .await
                    .expect("owned-only roster A");
                second
                    .snapshot_owned(&[&first.self_id])
                    .await
                    .expect("owned-only roster B");
                let a = first
                    .diagnostics()
                    .await
                    .expect("first aggregate RTC stats");
                let b = second
                    .diagnostics()
                    .await
                    .expect("second aggregate RTC stats");
                if a.sent_bytes > 0
                    && a.received_bytes > 0
                    && b.sent_bytes > 0
                    && b.received_bytes > 0
                {
                    break (a, b);
                }
                if Instant::now() >= deadline {
                    break (a, b);
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            };
            eprintln!(
                "silent SFU: both transport-connected, published and subscribed; A sent/received {}/{}, B sent/received {}/{} bytes (isolated virtual devices)",
                first_stats.sent_bytes,
                first_stats.received_bytes,
                second_stats.sent_bytes,
                second_stats.received_bytes
            );
            // Log only directions/counts, never SDP, identifiers or capabilities.
            for session in [&first, &second] {
                eprintln!(
                    "negotiated directions: {:?}; received tracks: {}",
                    session
                        .peer
                        .transceivers()
                        .iter()
                        .map(|t| t.current_direction())
                        .collect::<Vec<_>>(),
                    session.local_control.playback.lock().unwrap().tracks.len()
                );
            }
            first.close_local();
            second.close_local();
            // A failed RTP assertion must not terminate the test process before
            // the remote cleanup requests complete. Local media is already shut.
            let (first_leave, second_leave) = tokio::join!(
                first.api.post_empty("leave", &first.token, json!({})),
                second.api.post_empty("leave", &second.token, json!({}))
            );
            first_leave.expect("remote leave A");
            first.token.clear();
            second_leave.expect("remote leave B");
            second.token.clear();
            assert!(first_control.is_cancelled() && second_control.is_cancelled());
            assert!(
                first_stats.sent_bytes > 0
                    && first_stats.received_bytes > 0
                    && second_stats.sent_bytes > 0
                    && second_stats.received_bytes > 0,
                "No two-way RTP within 10s (aggregate counters above)"
            );
        };
        tokio::time::timeout(Duration::from_secs(55), work)
            .await
            .expect("silent SFU smoke exceeded 55s; local Drop closed media");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn subscription_answer_receives_rtp_on_existing_transport() {
        // No platform ADM: both factories use synthetic audio only. Model the
        // SFU adding a send-only MID after our send-only publication connects.
        let client_factory = PeerConnectionFactory::loopback_only();
        let server_factory = PeerConnectionFactory::loopback_only();
        let mut config = RtcConfiguration::default();
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        let client = client_factory
            .create_peer_connection(config.clone())
            .unwrap();
        let server = server_factory.create_peer_connection(config).unwrap();
        let (published_tx, published_rx) = std::sync::mpsc::channel();
        server.on_track(Some(Box::new(move |event| {
            let _ = published_tx.send(event.track);
        })));
        let control = JoinControl::new();
        control.activate().unwrap();
        let (remote_tx, remote_rx) = std::sync::mpsc::channel();
        let callback_control = control.clone();
        client.on_track(Some(Box::new(move |event| {
            let _ =
                callback_control.add_remote_track("remote-microphone".into(), event.track.clone());
            remote_tx.send(event.track).unwrap();
        })));
        let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
        let publication = client_factory.create_audio_track("publication", source.clone());
        client
            .add_transceiver(
                publication.into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["publisher".into()],
                    send_encodings: vec![],
                },
            )
            .unwrap();
        let offer = client.create_offer(OfferOptions::default()).await.unwrap();
        client.set_local_description(offer).await.unwrap();
        assert!(!restart_offer_options(&client).offer_to_receive_audio);
        // As with the SFU, only the answerer sends gathered candidates.
        server
            .set_remote_description(local_sdp(&client).unwrap().parse(SdpType::Offer).unwrap())
            .await
            .unwrap();
        let answer = server
            .create_answer(AnswerOptions::default())
            .await
            .unwrap();
        server.set_local_description(answer).await.unwrap();
        wait_for_ice(&server).await.unwrap();
        client
            .set_remote_description(local_sdp(&server).unwrap().parse(SdpType::Answer).unwrap())
            .await
            .unwrap();
        wait_for_connection(&client).await.unwrap();

        let published_track = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(track) = published_rx.try_recv() {
                    break track;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let MediaStreamTrack::Audio(published_track) = published_track else {
            panic!("audio publication")
        };
        let mut decoded =
            libwebrtc::audio_stream::native::NativeAudioStream::new(published_track, 48_000, 1);
        let raw = AudioFrame {
            data: (0..480)
                .map(|n| (3_000.0 * (std::f64::consts::TAU * n as f64 / 48.0).sin()) as i16)
                .collect(),
            sample_rate: 48_000,
            num_channels: 1,
            samples_per_channel: 480,
        };
        let mut processor = VoiceProcessor::default();
        control.set_input_processing(175, 0).unwrap();
        for _ in 0..80 {
            let settings = *control.input_processing.lock().unwrap();
            publish_processed_input(&source, &mut processor, &raw, settings)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut peak = 0u16;
        // The first frames can still be the decoder warming up on a slow
        // runner; read up to everything that was sent until the voice shows.
        for _ in 0..80 {
            if peak > 1_000 {
                break;
            }
            let frame = tokio::time::timeout(Duration::from_secs(2), decoded.next_frame())
                .await
                .unwrap()
                .unwrap();
            peak = peak.max(
                frame
                    .data
                    .iter()
                    .map(|sample| sample.unsigned_abs())
                    .max()
                    .unwrap_or(0),
            );
        }
        assert!(
            peak > 1_000,
            "processed live source must reach a decoded local peer"
        );
        control.set_input_processing(0, 90).unwrap();
        for _ in 0..80 {
            let settings = *control.input_processing.lock().unwrap();
            publish_processed_input(&source, &mut processor, &raw, settings)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut quiet = u16::MAX;
        for _ in 0..20 {
            let frame = tokio::time::timeout(Duration::from_secs(2), decoded.next_frame())
                .await
                .unwrap()
                .unwrap();
            quiet = quiet.min(
                frame
                    .data
                    .iter()
                    .map(|sample| sample.unsigned_abs())
                    .max()
                    .unwrap_or(0),
            );
        }
        assert!(
            quiet < peak / 4,
            "zero input gain must silence locally decoded publication"
        );

        let remote_source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 0);
        let remote = server_factory.create_audio_track("subscription", remote_source.clone());
        let sender = server
            .add_transceiver(
                remote.into(),
                RtpTransceiverInit {
                    direction: RtpTransceiverDirection::SendOnly,
                    stream_ids: vec!["remote-publisher".into()],
                    send_encodings: vec![],
                },
            )
            .unwrap();
        control
            .set_playback_preferences(
                180,
                &BTreeMap::from([(
                    "remote-microphone".into(),
                    TrackPlayback {
                        gain_percent: 75,
                        muted: false,
                    },
                )]),
            )
            .unwrap();
        let offer = server
            .create_offer(OfferOptions {
                offer_to_receive_audio: true,
                ..OfferOptions::default()
            })
            .await
            .unwrap();
        server.set_local_description(offer).await.unwrap();
        client
            .set_remote_description(local_sdp(&server).unwrap().parse(SdpType::Offer).unwrap())
            .await
            .unwrap();
        let answer = client
            .create_answer(AnswerOptions::default())
            .await
            .unwrap();
        client.set_local_description(answer).await.unwrap();
        server
            .set_remote_description(local_sdp(&client).unwrap().parse(SdpType::Answer).unwrap())
            .await
            .unwrap();
        assert_eq!(
            sender.current_direction(),
            Some(RtpTransceiverDirection::SendOnly)
        );

        let remote_track = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(track) = remote_rx.try_recv() {
                    break track;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("native remote audio callback");
        let MediaStreamTrack::Audio(audio) = remote_track else {
            panic!("expected audio track")
        };
        assert!(
            (audio.volume() - 1.35).abs() < 0.001,
            "WebRTC remote source must receive combined software gain"
        );
        control.set_remote_muted("remote-microphone", true).unwrap();
        assert_eq!(audio.volume(), 0.0);
        assert!(!audio.enabled());
        control
            .set_remote_muted("remote-microphone", false)
            .unwrap();
        assert!((audio.volume() - 1.35).abs() < 0.001);

        control
            .playback
            .lock()
            .unwrap()
            .track_owners
            .insert("remote-microphone".into(), "remote-person".into());
        tokio::spawn(control.clone().meter_remote_track(
            "remote-microphone".into(),
            audio.clone(),
            Arc::new(AtomicBool::new(true)),
        ));
        // Locally muting someone only changes what you hear, as on web.
        control.set_remote_muted("remote-microphone", true).unwrap();
        let speech = AudioFrame {
            data: (0..480)
                .map(|n| (1_500.0 * (std::f64::consts::TAU * n as f64 / 48.0).sin()) as i16)
                .collect(),
            sample_rate: 48_000,
            num_channels: 1,
            samples_per_channel: 480,
        };
        let lit = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                remote_source.capture_frame(&speech).await.unwrap();
                if let Some(loud) = control.voice_activity().participants.get("remote-person") {
                    break *loud;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("decoded remote speech must mark its owner speaking");
        control
            .set_remote_muted("remote-microphone", false)
            .unwrap();
        let zero = AudioFrame::new(48_000, 1, 480);
        for _ in 0..60 {
            remote_source.capture_frame(&zero).await.unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let settled = control.voice_activity().participants["remote-person"];
        for _ in 0..30 {
            remote_source.capture_frame(&zero).await.unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(settled >= lit);
        assert_eq!(
            control.voice_activity().participants["remote-person"],
            settled,
            "decoded silence must not refresh speaking"
        );

        let work = async {
            loop {
                remote_source.capture_frame(&zero).await.unwrap();
                let received: u64 = client
                    .get_stats()
                    .await
                    .unwrap()
                    .into_iter()
                    .filter_map(|stat| match stat {
                        RtcStats::InboundRtp(stat) => Some(stat.inbound.bytes_received),
                        _ => None,
                    })
                    .sum();
                if received > 0 {
                    return received;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let received = tokio::time::timeout(Duration::from_secs(5), work).await;
        let restart = client
            .create_offer(restart_offer_options(&client))
            .await
            .unwrap();
        client.set_local_description(restart).await.unwrap();
        server
            .set_remote_description(local_sdp(&client).unwrap().parse(SdpType::Offer).unwrap())
            .await
            .unwrap();
        let answer = server
            .create_answer(AnswerOptions::default())
            .await
            .unwrap();
        server.set_local_description(answer).await.unwrap();
        wait_for_ice(&server).await.unwrap();
        client
            .set_remote_description(local_sdp(&server).unwrap().parse(SdpType::Answer).unwrap())
            .await
            .unwrap();
        let receives_after_restart = client.transceivers().iter().any(|transceiver| {
            transceiver.current_direction() == Some(RtpTransceiverDirection::RecvOnly)
        });
        let directions_after_restart: Vec<_> = client
            .transceivers()
            .iter()
            .map(|t| t.current_direction())
            .collect();
        let receiving_again = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                remote_source.capture_frame(&zero).await.unwrap();
                let total: u64 = client
                    .get_stats()
                    .await
                    .unwrap()
                    .into_iter()
                    .filter_map(|stat| match stat {
                        RtcStats::InboundRtp(stat) => Some(stat.inbound.bytes_received),
                        _ => None,
                    })
                    .sum();
                if total > received.as_ref().copied().unwrap_or(0) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        client.close();
        server.close();
        assert!(
            received.is_ok(),
            "subscription must receive RTP, not merely connect"
        );
        assert!(
            receives_after_restart,
            "ICE renewal must retain the subscribed receive direction"
        );
        assert_eq!(
            directions_after_restart,
            vec![
                Some(RtpTransceiverDirection::SendOnly),
                Some(RtpTransceiverDirection::RecvOnly)
            ]
        );
        assert!(
            receiving_again.is_ok(),
            "ICE renewal must resume received RTP"
        );
    }

    #[tokio::test]
    async fn initial_offer_serializes_pending_local_not_missing_current() {
        let factory = PeerConnectionFactory::loopback_only();
        let mut config = RtcConfiguration::default();
        config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
        let peer = factory.create_peer_connection(config).unwrap();
        let _channel = peer
            .create_data_channel("probe", Default::default())
            .unwrap();
        peer.add_transceiver_for_media(
            MediaType::Audio,
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::RecvOnly,
                stream_ids: vec![],
                send_encodings: vec![],
            },
        )
        .unwrap();
        let offer = peer.create_offer(OfferOptions::default()).await.unwrap();
        peer.set_local_description(offer).await.unwrap();
        assert!(peer.current_local_description().is_none());
        wait_for_ice(&peer).await.unwrap();
        assert_eq!(
            peer.ice_gathering_state(),
            libwebrtc::peer_connection::IceGatheringState::Complete
        );
        let sent = local_sdp(&peer).unwrap();
        assert_eq!(sent.kind, "offer");
        assert!(sent.sdp.contains("a=ice-ufrag:"));
        assert!(
            sent.sdp.contains("a=candidate:"),
            "gathered offer must contain a usable candidate"
        );
        peer.close();
    }

    #[tokio::test]
    async fn missing_saved_microphone_fails_join_before_taking_a_seat() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let api = MediaApi::new(&base, None, None).unwrap();
        let error = NativeSession::join(
            api,
            "Guest",
            AudioIntent::default(),
            Some("missing-microphone"),
            None,
            &JoinControl::new(),
            None,
        )
        .await
        .err()
        .expect("a missing microphone fails the join");
        assert!(error.to_string().ends_with("unavailable"), "{error}");
        // Nothing reached the media API: no seat to leave, no roster entry.
        assert!(listener.accept().is_err());
    }

    #[tokio::test]
    async fn cancellation_interrupts_silent_join_before_native_capture() {
        use std::sync::mpsc;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (seen, request_seen) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = receive(&mut stream);
            seen.send(request).unwrap();
            thread::sleep(Duration::from_millis(300));
        });
        let base = Url::parse(&format!("http://{address}/")).unwrap();
        let api = MediaApi::new(&base, None, None).unwrap();
        let control = JoinControl::new();
        let cancelling = control.clone();
        thread::spawn(move || {
            let request = request_seen.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(request.starts_with("POST /api/media/join "));
            cancelling.set_input_processing(175, 85).unwrap();
            assert_eq!(
                cancelling.input_processing.lock().unwrap().gain_percent,
                175
            );
            assert_eq!(cancelling.input_processing.lock().unwrap().strength, 85);
            cancelling.select_input("pending-microphone").unwrap();
            cancelling.select_default_output().unwrap();
            assert_eq!(
                cancelling.device_intent.lock().unwrap().input,
                Some(Some("pending-microphone".into()))
            );
            assert_eq!(cancelling.device_intent.lock().unwrap().output, Some(None));
            cancelling.cancel();
        });
        let started = Instant::now();
        let result = NativeSession::join(
            api,
            "Guest",
            AudioIntent::default(),
            None,
            None,
            &control,
            None,
        )
        .await;
        assert!(
            matches!(result, Err(VoiceError::Local(ref detail)) if detail == "voice join cancelled")
        );
        assert!(started.elapsed() < Duration::from_millis(250));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn media_denial_is_distinct_from_provider_retry_even_with_same_http_status() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for (status, body) in [
                (
                    "403 Forbidden",
                    r#"{"error":"membership revoked","code":"access_denied"}"#,
                ),
                (
                    "403 Forbidden",
                    r#"{"error":"provider failed","code":"ice_restart_retry"}"#,
                ),
                (
                    "503 Service Unavailable",
                    r#"{"error":"provider offline","code":"ice_restart_retry"}"#,
                ),
                (
                    "502 Bad Gateway",
                    r#"{"error":"invalid answer","code":"ice_restart_invalid"}"#,
                ),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = receive(&mut stream);
                stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nx-caper-error-id: 11111111-2222-3333-4444-555555555555\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            }
        });
        let base = Url::parse(&format!("http://{address}/")).unwrap();
        let api = MediaApi::new(&base, Some("chan00000001"), Some("account".into())).unwrap();
        let revoked = api
            .post::<Value>("snapshot", Some("media"), json!({}))
            .await
            .unwrap_err();
        assert_eq!(
            (revoked.status, revoked.code.as_deref()),
            (Some(403), Some("access_denied"))
        );
        assert_eq!(revoked.operation.as_deref(), Some("snapshot"));
        assert_eq!(
            revoked.error_id.as_deref(),
            Some("11111111-2222-3333-4444-555555555555")
        );
        assert!(revoked.denied());
        assert!(!revoked.retryable());
        let provider = api
            .post::<Value>("restart-ice", Some("media"), json!({}))
            .await
            .unwrap_err();
        assert_eq!(provider.status, Some(403));
        assert!(!provider.denied());
        assert!(provider.retryable());
        let unavailable = api
            .post::<Value>("restart-ice", Some("media"), json!({}))
            .await
            .unwrap_err();
        assert_eq!(unavailable.status, Some(503));
        assert!(unavailable.retryable());
        let invalid = api
            .post::<Value>("restart-ice", Some("media"), json!({}))
            .await
            .unwrap_err();
        assert!(!invalid.retryable());
        assert!(VoiceError::Media(invalid).terminal());
        assert!(VoiceError::Local("invalid SDP".into()).terminal());
        server.join().unwrap();
    }

    #[test]
    fn reapplying_audio_holds_the_device_gate_before_reading_current_intent() {
        let control = JoinControl::new();
        let mut audio = control.audio.lock().unwrap();
        let worker_control = control.clone();
        let worker = thread::spawn(move || worker_control.enforce_local_audio());
        let deadline = Instant::now() + Duration::from_secs(2);
        let serialized = loop {
            if matches!(
                control.local.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ) {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            thread::sleep(Duration::from_millis(1));
        };
        *audio = (true, false);
        drop(audio);
        worker.join().unwrap().unwrap();
        assert!(
            serialized,
            "Reapplication must not read intent before acquiring the device gate"
        );
        assert_eq!(*control.audio.lock().unwrap(), (true, false));
    }

    #[tokio::test]
    async fn native_mute_and_deafen_match_web_state_contract() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for (sequence, muted, deafened) in [
                (1, true, false),
                (2, true, true),
                (3, true, false),
                (4, true, true),
                (5, false, false),
                (6, true, true),
                (7, false, false),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let request = receive(&mut stream);
                assert!(request.starts_with("POST /api/media/state "));
                assert!(request.contains(&format!("\"sequence\":{sequence}")));
                assert!(request.contains(&format!("\"muted\":{muted}")));
                assert!(request.contains(&format!("\"deafened\":{deafened}")));
                stream.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            }
        });
        let factory = PeerConnectionFactory::default();
        let api = MediaApi::new(
            &Url::parse(&format!("http://{address}/")).unwrap(),
            None,
            None,
        )
        .unwrap();
        let mut session = NativeSession {
            api,
            local_control: JoinControl::new(),
            silence_task: tokio::spawn(async {}),
            live_task: tokio::spawn(async {}),
            peer: factory
                .create_peer_connection(RtcConfiguration::default())
                .unwrap(),
            microphone: factory.create_device_audio_track("test-mic").into(),
            factory,
            token: "test-token".into(),
            self_id: "self".into(),
            subscriptions: Arc::new(Mutex::new(BTreeMap::new())),
            state_sequence: 0,
            audio_intent: AudioIntent::default(),
            turn: None,
            restart_sequence: 1,
            pending_restart: None,
            previous_stats: None,
            join_timing: None,
            checks: None,
            share_settings: None,
            watching: BTreeSet::new(),
            share: None,
        };
        session.local_control.set_local_audio(true, false).unwrap();
        session.set_muted(true).await.unwrap();
        session.set_deafened(true).await.unwrap();
        session.set_deafened(true).await.unwrap();
        session.set_deafened(false).await.unwrap();
        assert!(session.audio_intent.muted);
        assert_eq!(*session.local_control.audio.lock().unwrap(), (true, false));
        session.set_deafened(false).await.unwrap();
        session.set_deafened(true).await.unwrap();
        session.set_muted(false).await.unwrap();
        session.set_deafened(true).await.unwrap();
        session.set_deafened(false).await.unwrap();
        assert!(!session.audio_intent.muted && !session.audio_intent.deafened);
        assert_eq!(
            *session.local_control.audio.lock().unwrap(),
            (true, false),
            "queued signaling cannot overwrite newer synchronous capture intent"
        );
        server.join().unwrap();
    }

    #[tokio::test]
    async fn departed_track_and_close_retry_preserve_session_until_revoked() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for (operation, status, body) in [
                (
                    "subscribe",
                    "404 Not Found",
                    r#"{"code":"track_gone","error":"track unavailable"}"#,
                ),
                (
                    "close",
                    "503 Service Unavailable",
                    r#"{"error":"temporary"}"#,
                ),
                ("close", "204 No Content", ""),
                ("close", "404 Not Found", r#"{"error":"track not found"}"#),
                ("snapshot", "403 Forbidden", r#"{"error":"access revoked"}"#),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let request = receive(&mut stream);
                assert!(request.starts_with(&format!(
                    "POST /api/channels/chan00000001/media/{operation} "
                )));
                stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            }
        });
        let api = MediaApi::new(
            &Url::parse(&format!("http://{address}/")).unwrap(),
            Some("chan00000001"),
            Some("account".into()),
        )
        .unwrap();
        let factory = PeerConnectionFactory::default();
        let peer = factory
            .create_peer_connection(RtcConfiguration::default())
            .unwrap();
        let audio: MediaStreamTrack = factory.create_device_audio_track("test-mic").into();
        audio.set_enabled(true);
        let receiver: MediaStreamTrack = factory.create_device_audio_track("test-receiver").into();
        receiver.set_enabled(true);
        let mut session = NativeSession {
            api,
            local_control: JoinControl::new(),
            silence_task: tokio::spawn(async {}),
            live_task: tokio::spawn(async {}),
            factory,
            peer: peer.clone(),
            token: "media-token".into(),
            self_id: "self".into(),
            microphone: audio.clone(),
            subscriptions: Arc::new(Mutex::new(BTreeMap::new())),
            state_sequence: 0,
            audio_intent: AudioIntent::default(),
            turn: None,
            restart_sequence: 1,
            pending_restart: None,
            previous_stats: None,
            join_timing: None,
            checks: None,
            share_settings: None,
            watching: BTreeSet::new(),
            share: None,
        };
        session.subscribe("not-ready").await.unwrap();
        assert_eq!(session.token, "media-token");
        assert!(audio.enabled());
        assert_ne!(peer.connection_state(), PeerConnectionState::Closed);
        assert!(session.subscriptions.lock().unwrap().is_empty());
        session
            .subscriptions
            .lock()
            .unwrap()
            .insert("departed".into(), "remote-mid".into());
        let _ = session
            .local_control
            .add_remote_track("departed".into(), receiver.clone());
        assert!(session.unsubscribe("departed").await.is_err());
        assert!(
            !receiver.enabled(),
            "Local playback must stop even when remote close fails"
        );
        assert_eq!(
            session
                .subscriptions
                .lock()
                .unwrap()
                .get("departed")
                .map(String::as_str),
            Some("remote-mid")
        );
        session.unsubscribe("departed").await.unwrap();
        assert!(session.subscriptions.lock().unwrap().is_empty());
        // The server already dropped subscriptions to a participant who left:
        // close answers 404, which is closed, not a reason to end the call.
        session
            .subscriptions
            .lock()
            .unwrap()
            .insert("left".into(), "left-mid".into());
        session.unsubscribe("left").await.unwrap();
        assert!(session.subscriptions.lock().unwrap().is_empty());
        assert_eq!(session.token, "media-token");
        assert_ne!(peer.connection_state(), PeerConnectionState::Closed);
        let error = session.snapshot().await.unwrap_err();
        assert!(
            matches!(error, VoiceError::Media(MediaError { status: Some(403), ref detail, .. }) if detail == "access revoked")
        );
        assert!(session.token.is_empty());
        assert!(!audio.enabled());
        assert_eq!(peer.connection_state(), PeerConnectionState::Closed);
        server.join().unwrap();
    }

    #[tokio::test]
    async fn isolated_snapshot_rejects_unowned_tracks_before_subscribing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = receive(&mut stream);
            assert!(request.starts_with("POST /api/media/snapshot "));
            let body = r#"{"participants":[{"id":"self","name":"A","muted":false,"deafened":false,"tracks":[]},{"id":"stranger","name":"Another person","muted":false,"deafened":false,"tracks":[{"id":"foreign-track","kind":"microphone"}]}]}"#;
            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        });
        let api = MediaApi::new(
            &Url::parse(&format!("http://{address}/")).unwrap(),
            None,
            None,
        )
        .unwrap();
        let factory = PeerConnectionFactory::default();
        let peer = factory
            .create_peer_connection(RtcConfiguration::default())
            .unwrap();
        let mut session = NativeSession {
            api,
            local_control: JoinControl::new(),
            silence_task: tokio::spawn(async {}),
            live_task: tokio::spawn(async {}),
            factory: factory.clone(),
            peer,
            token: "local-test-token".into(),
            self_id: "self".into(),
            microphone: factory.create_device_audio_track("local-test-mic").into(),
            subscriptions: Arc::new(Mutex::new(BTreeMap::new())),
            state_sequence: 0,
            audio_intent: AudioIntent::default(),
            turn: None,
            restart_sequence: 1,
            pending_restart: None,
            previous_stats: None,
            join_timing: None,
            checks: None,
            share_settings: None,
            watching: BTreeSet::new(),
            share: None,
        };
        let error = session.snapshot_owned(&[]).await.unwrap_err();
        assert!(
            matches!(error, VoiceError::Local(ref detail) if detail.contains("unrelated voice participant"))
        );
        assert!(session.subscriptions.lock().unwrap().is_empty());
        server.join().unwrap();
    }

    #[tokio::test]
    async fn restart_retries_identical_offer_then_retries_ack_without_another_offer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, body) in [
                ("503 Service Unavailable", r#"{"code":"ice_restart_retry"}"#),
                (
                    "200 OK",
                    r#"{"sessionDescription":{"type":"answer","sdp":"answer-bytes"}}"#,
                ),
                ("503 Service Unavailable", r#"{"code":"ice_restart_retry"}"#),
                ("204 No Content", ""),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                requests.push(receive(&mut stream));
                stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
            }
            requests
        });
        let base = Url::parse(&format!("http://{address}/")).unwrap();
        let api = MediaApi::new(&base, None, None).unwrap();
        let mut pending = PendingRestart {
            generation: TurnGeneration {
                generation: "turn-two".into(),
                refresh_after_ms: 1000,
                expires_in_ms: 5000,
            },
            sequence: 7,
            offer: Sdp {
                kind: "offer".into(),
                sdp: "exact-ufrag-and-candidates".into(),
            },
            answer_applied: false,
        };
        assert!(
            pending
                .offer(&api, "media-token")
                .await
                .unwrap_err()
                .retryable()
        );
        let answer = pending
            .offer(&api, "media-token")
            .await
            .unwrap()
            .session_description
            .unwrap();
        assert_eq!(answer.sdp, "answer-bytes");
        pending.answer_applied = true;
        assert!(
            pending
                .ack(&api, "media-token")
                .await
                .unwrap_err()
                .retryable()
        );
        pending.ack(&api, "media-token").await.unwrap();
        let requests = server.join().unwrap();
        assert_eq!(
            requests[0].split("\r\n\r\n").nth(1),
            requests[1].split("\r\n\r\n").nth(1)
        );
        assert!(requests[0].contains("exact-ufrag-and-candidates"));
        assert!(requests[2].starts_with("POST /api/media/restart-ice-ack "));
        assert!(requests[3].starts_with("POST /api/media/restart-ice-ack "));
        assert_eq!(
            requests[2].split("\r\n\r\n").nth(1),
            requests[3].split("\r\n\r\n").nth(1)
        );
        assert!(requests[2].contains("\"sequence\":7"));
    }

    fn receive(stream: &mut std::net::TcpStream) -> String {
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        loop {
            let read = stream.read(&mut buffer).unwrap();
            request.extend_from_slice(&buffer[..read]);
            let Some(headers) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
                continue;
            };
            let header = String::from_utf8_lossy(&request[..headers + 4]);
            let length = header
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .and_then(|value| value.parse::<usize>().ok())
                })
                .unwrap_or_default();
            if request.len() >= headers + 4 + length {
                return String::from_utf8(request).unwrap();
            }
        }
    }

    #[tokio::test]
    async fn account_and_media_capabilities_are_separate_headers_never_urls() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                requests.push(receive(&mut stream));
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .unwrap();
            }
            requests
        });
        let base = Url::parse(&format!("http://{address}/")).unwrap();
        let api =
            MediaApi::new(&base, Some("chan00000001"), Some("account-secret".into())).unwrap();
        let _: Value = api.post("join", None, json!({})).await.unwrap();
        let _: Value = api
            .post("snapshot", Some("media-secret"), json!({}))
            .await
            .unwrap();
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("POST /api/channels/chan00000001/media/join "));
        assert!(requests[1].starts_with("POST /api/channels/chan00000001/media/snapshot "));
        assert!(requests.iter().all(|request| {
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer account-secret")
        }));
        assert!(
            !requests[0]
                .to_ascii_lowercase()
                .contains("x-caper-media-token")
        );
        assert!(
            requests[1]
                .to_ascii_lowercase()
                .contains("x-caper-media-token: media-secret")
        );
        assert!(
            requests
                .iter()
                .all(|request| !request.lines().next().unwrap().contains("secret"))
        );
    }

    #[tokio::test]
    async fn public_general_uses_only_the_media_capability_header() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = receive(&mut stream);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                )
                .unwrap();
            request
        });
        let base = Url::parse(&format!("http://{address}/")).unwrap();
        let api = MediaApi::new(&base, None, None).unwrap();
        let _: Value = api
            .post("snapshot", Some("public-media-secret"), json!({}))
            .await
            .unwrap();
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /api/media/snapshot "));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("x-caper-media-token: public-media-secret")
        );
        assert!(!request.to_ascii_lowercase().contains("authorization:"));
        assert!(!request.lines().next().unwrap().contains("secret"));
    }
}
