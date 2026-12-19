//! A voice call and the audio tests: joining, the roster, mute and deafen,
//! devices, the microphone test and the speaker test. UI-free: it reports
//! through `Repaint`, and each client draws `Voice`'s fields its own way.

use crate::{media_gateway, state, voice_media as media};
use media::mic_test::{self, MicTest, MicTestControl, PlaybackToken, SpeakerTestControl};
use media::screen_share::{ShareChoice, ShareSource};
use media::{
    JoinControl, MediaApi, NativeSession, Participant, ScreenFrame, ShareSettings, Snapshot,
    TrackPlayback, VoiceActivity, VoiceError,
};
use serde::{Deserialize, Serialize};
use state::{CallContext, CallState, Phase};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

/// Asks the UI to read `Voice`'s reports: now, or after a delay. Called
/// from background threads.
#[derive(Clone)]
pub struct Repaint(Arc<dyn Fn(Option<Duration>) + Send + Sync>);

impl Repaint {
    pub fn new(wake: impl Fn(Option<Duration>) + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    fn request_repaint(&self) {
        (self.0)(None);
    }

    fn request_repaint_after(&self, delay: Duration) {
        (self.0)(Some(delay));
    }
}

/// A call's running time: `mm:ss`, then `h:mm:ss` from an hour (web's).
pub fn session_duration(started_at: u64, now: u64) -> String {
    let seconds = now.saturating_sub(started_at) / 1_000;
    let tail = format!("{:02}:{:02}", seconds / 60 % 60, seconds % 60);
    if seconds < 3_600 {
        tail
    } else {
        format!("{}:{tail}", seconds / 3_600)
    }
}

/// A room card's one line of names: "Maya", "Maya and Alex", "Maya, Alex
/// and Sam", or "Maya, Alex and 3 more".
pub fn room_names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first, second] => format!("{first} and {second}"),
        [first, second, third] => format!("{first}, {second} and {third}"),
        [first, second, rest @ ..] => format!("{first}, {second} and {} more", rest.len()),
    }
}

/// A live room's line while your account is in its call on another device.
pub const ON_ANOTHER_DEVICE: &str = "In this call on another device";

/// A live room's line on a device that isn't in its call: who's there, or
/// `ON_ANOTHER_DEVICE` when your account is there from another device and
/// this one isn't `joining` it.
pub fn room_line(people: &[crate::model::VoiceOccupant], joining: bool) -> String {
    if !joining && people.iter().any(|person| person.own) {
        return ON_ANOTHER_DEVICE.to_owned();
    }
    let names: Vec<&str> = people.iter().map(|person| person.name.as_str()).collect();
    room_names(&names)
}

/// Web keeps a voice lit this long after its last loud 32 ms window.
pub const SPEAKING_RELEASE: Duration = Duration::from_millis(180);

/// A muted voice is never shown speaking, whatever its last level.
pub fn speaking_at(last_loud: Option<Instant>, muted: bool, now: Instant) -> bool {
    !muted && last_loud.is_some_and(|loud| now.saturating_duration_since(loud) < SPEAKING_RELEASE)
}

/// Your DM call's status while it rings the others and nobody has joined.
pub const CALLING: &str = "Calling\u{2026}";
/// Your DM call's status once it stopped ringing and nobody joined.
pub const NO_ANSWER: &str = "No answer";

/// The call's status while its input is gone and none replaced it.
pub const MICROPHONE_DISCONNECTED: &str = "Microphone disconnected";
/// What the call says when it mutes for a lost input, or cannot unmute.
pub const MICROPHONE_DISCONNECTED_DETAIL: &str =
    "Your microphone disconnected. Connect a microphone or choose another input and try again.";
/// Said when sound was requested for a share but could not be captured
/// without echoing Caper's own output (e.g. an older Windows build or no
/// PipeWire/PulseAudio loopback available).
pub const SHARE_WITHOUT_SOUND: &str = "Your screen is shared without sound: this computer couldn\u{2019}t capture sound without echoing the call.";
/// Said when nobody answered "Still sharing?" in time.
pub const SHARE_UNANSWERED: &str =
    "Your screen share stopped because nobody answered \u{201c}Still sharing?\u{201d}.";
/// Said when your share stopped without you stopping it.
pub const SHARE_ENDED: &str = "Your screen share ended.";
/// A roster sent just before your share committed can arrive after it.
const SHARE_ROSTER_GRACE: Duration = Duration::from_secs(5);

/// Your screen share, from Share until it stops.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnShare {
    /// The shared screen or window's title for local preview labels.
    pub title: String,
    /// Whether sound was requested (while starting) or is live (once published).
    pub audio: bool,
    /// The API accepted it: until then the picker or publication is pending.
    pub published: Option<Instant>,
    /// When \u{201c}Still sharing?\u{201d} next appears.
    check_at: Option<Instant>,
    /// \u{201c}Still sharing?\u{201d} is showing, and the share stops at this time.
    pub check_deadline: Option<Instant>,
}

/// An input reopened after a loss that goes again this soon is not reopened
/// a second time (web's rule), so a dying device cannot reopen forever.
const MICROPHONE_RECOVERY_WINDOW: Duration = Duration::from_secs(10);

/// Whether a lost input may be replaced by the system default: once, and
/// not again while that replacement is younger than the recovery window.
fn may_reopen_input(reopened: Option<Instant>, now: Instant) -> bool {
    reopened.is_none_or(|at| now.saturating_duration_since(at) >= MICROPHONE_RECOVERY_WINDOW)
}

/// Whether the device list says the input in use has gone: a chosen input
/// that is no longer listed or, on the system default, the device that was
/// the default when the call opened it. A default that only moved to another
/// device is not a loss while the old one is still there.
fn input_gone(chosen: Option<&str>, captured_default: Option<&str>, inputs: &[Input]) -> bool {
    match (chosen, captured_default) {
        (Some(id), _) => !inputs.iter().any(|(guid, _)| guid == id),
        (None, Some(was)) => !inputs.iter().any(|(_, name)| name == was),
        (None, None) => false,
    }
}

/// An input's device ID and name.
type Input = (String, String);

/// Measured steps of the current join, from the Join click (web `joinTiming`).
/// Desktop publishes inside its session setup and has no separate microphone
/// or live-update step to time, so only these are reported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JoinTimes {
    pub joined_ms: f64,
    pub session_ms: f64,
    pub transport_ms: f64,
    pub ice_ms: Option<f64>,
    pub roster_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub input: Option<String>,
    pub output: Option<String>,
    pub master_percent: u16,
    pub input_percent: u16,
    pub processing_strength: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            input: None,
            output: None,
            master_percent: 100,
            input_percent: 100,
            processing_strength: 25,
        }
    }
}

impl Preferences {
    pub fn restore(json: &str) -> Self {
        let mut preferences: Self = serde_json::from_str(json).unwrap_or_default();
        preferences.master_percent = preferences.master_percent.min(200);
        preferences.input_percent = preferences.input_percent.min(200);
        preferences.processing_strength = preferences.processing_strength.min(100);
        preferences
    }
}

/// Web's input meter: 40 bars, a new level every 80 ms while recording.
pub const INPUT_METER_BARS: usize = 40;
const INPUT_METER_INTERVAL: Duration = Duration::from_millis(80);
/// Short debounce after the last slider change before re-preparing.
const PREPARE_DELAY: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recorded {
    pub seconds: f32,
    /// No enhanced sample above 0.001 full scale, as web checks.
    pub silent: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MicrophoneState {
    Idle,
    Preparing,
    Recording(Instant),
    /// User pressed Stop recording; capture is closing and finalising the clip.
    Finishing,
    /// A changed volume or enhancement is preparing a new comparison.
    Processing(Recorded),
    Ready(Recorded),
    Playing {
        recorded: Recorded,
        enhanced: bool,
    },
}

enum MicCommand {
    Play(bool, u16, PlaybackToken),
    PlayFrom(bool, u16, PlaybackToken, f32),
    Prepare(u64, u16, u8),
    RecordAgain(u16, u8),
    SetOutput(Option<String>),
}

/// A voice chime (`shared/sounds`): yours as you join or leave, distinct
/// quieter cues as others come and go while you are in and not deafened,
/// subtle mute/deafen toggle foley, plus the DM call ring (while you call),
/// ringtone (while someone calls you) and no-answer cues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceSound {
    Join,
    Leave,
    PeerJoin,
    PeerLeave,
    Mute,
    Unmute,
    Deafen,
    Undeafen,
    Ring,
    Ringtone,
    NoAnswer,
}

impl VoiceSound {
    /// Plays the chime on the default speaker at the call's output volume
    /// (percent), reusing one idle-closing output stream instead of opening a
    /// fresh OS audio stream and thread per sound.
    pub fn play(self, volume_percent: u16) {
        let wav: &'static [u8] = match self {
            Self::Join => include_bytes!("../../../../shared/sounds/voice-join.wav"),
            Self::Leave => include_bytes!("../../../../shared/sounds/voice-leave.wav"),
            Self::PeerJoin => include_bytes!("../../../../shared/sounds/voice-peer-join.wav"),
            Self::PeerLeave => include_bytes!("../../../../shared/sounds/voice-peer-leave.wav"),
            Self::Mute => include_bytes!("../../../../shared/sounds/voice-mute.wav"),
            Self::Unmute => include_bytes!("../../../../shared/sounds/voice-unmute.wav"),
            Self::Deafen => include_bytes!("../../../../shared/sounds/voice-deafen.wav"),
            Self::Undeafen => include_bytes!("../../../../shared/sounds/voice-undeafen.wav"),
            Self::Ring => include_bytes!("../../../../shared/sounds/voice-ring.wav"),
            Self::Ringtone => include_bytes!("../../../../shared/sounds/voice-ringtone.wav"),
            Self::NoAnswer => include_bytes!("../../../../shared/sounds/voice-no-answer.wav"),
        };
        let ringtone =
            (self == Self::Ringtone).then(|| RINGTONE_GENERATION.load(Ordering::Relaxed));
        sound_player(Some((
            std::borrow::Cow::Borrowed(wav),
            f32::from(volume_percent) / 100.0,
            ringtone,
        )));
    }

    /// Cuts a playing ringtone short (Accept, Decline, or the call ending),
    /// so it doesn't play out its pulse.
    pub fn stop_ringtone() {
        RINGTONE_GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Bumped by [`VoiceSound::stop_ringtone`]; a ringtone plays while it holds
/// the value it started with.
static RINGTONE_GENERATION: AtomicU64 = AtomicU64::new(0);

/// A sound's encoded bytes, its volume, and the ringtone generation it
/// belongs to (`None` for sounds that always play out).
type Sound = (std::borrow::Cow<'static, [u8]>, f32, Option<u64>);

/// One shared sound player thread for voice chimes and Squishy Caper taps so
/// both reuse a single audio output stream and idle-close timer.
fn sound_player(sound: Option<Sound>) {
    use std::sync::OnceLock;
    use std::sync::mpsc::{self, RecvTimeoutError, Sender};

    const IDLE_CLOSE: Duration = Duration::from_secs(30);
    static PLAYER: OnceLock<Sender<Option<Sound>>> = OnceLock::new();
    let player = PLAYER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Option<Sound>>();
        let _ = std::thread::Builder::new()
            .name("caper-sound-player".into())
            .spawn(move || {
                while let Ok(mut next) = rx.recv() {
                    let Ok(mut stream) = rodio::OutputStreamBuilder::open_default_stream() else {
                        continue;
                    };
                    stream.log_on_drop(false);
                    loop {
                        if let Some((bytes, gain, ringtone)) = next
                            && let Ok(source) = rodio::Decoder::new(std::io::Cursor::new(bytes))
                        {
                            let source = rodio::Source::amplify(source, gain);
                            match ringtone {
                                Some(generation) => {
                                    stream.mixer().add(rodio::Source::periodic_access(
                                        rodio::Source::stoppable(source),
                                        Duration::from_millis(10),
                                        move |source| {
                                            if RINGTONE_GENERATION.load(Ordering::Relaxed)
                                                != generation
                                            {
                                                source.stop();
                                            }
                                        },
                                    ))
                                }
                                None => stream.mixer().add(source),
                            }
                        }
                        next = match rx.recv_timeout(IDLE_CLOSE) {
                            Ok(more) => more,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        };
                    }
                }
            });
        tx
    });
    let _ = player.send(sound);
}

/// Plays a tiny subtle Squishy Caper interaction sound on the default output
/// device with a short cooldown so rapid taps never stack audio threads.
pub fn play_squishy_sound(sound: crate::squishy::SquishySound, poke_index: u32) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let prev = LAST_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) < 42
        || LAST_MS
            .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }

    sound_player(Some((
        std::borrow::Cow::Owned(crate::squishy::synthesize_wav(sound, poke_index)),
        0.85,
        None,
    )));
}

/// Opens the Squishy Caper output ahead of the first squish (as the clicker
/// opens), so a cold audio device does not swallow it.
pub fn warm_squishy_sounds() {
    sound_player(None);
}

/// What the chimes compare between updates.
#[derive(Clone, Default, PartialEq, Eq)]
struct Heard {
    joining: bool,
    connected: bool,
    in_call: bool,
    self_id: String,
    others: BTreeSet<String>,
}

/// The chime between two updates; a cancelled join and a reconnect stay quiet.
fn voice_sound(before: &Heard, after: &Heard, deafened: bool) -> Option<VoiceSound> {
    if before.joining && after.connected {
        return Some(VoiceSound::Join);
    }
    if before.in_call && !after.in_call {
        return Some(VoiceSound::Leave);
    }
    if !before.connected || !after.connected || deafened || before.self_id.is_empty() {
        return None;
    }
    if before.self_id != after.self_id {
        return None;
    }
    if !after.others.is_subset(&before.others) {
        Some(VoiceSound::PeerJoin)
    } else if !before.others.is_subset(&after.others) {
        Some(VoiceSound::PeerLeave)
    } else {
        None
    }
}

/// Which participants are actively speaking (local, remote participant IDs).
type SpeakingSet = (bool, BTreeSet<String>);

fn active_speaking(activity: &VoiceActivity, now: Instant) -> SpeakingSet {
    let local = activity
        .local
        .is_some_and(|loud| now.saturating_duration_since(loud) < SPEAKING_RELEASE);
    let participants = activity
        .participants
        .iter()
        .filter(|(_, loud)| now.saturating_duration_since(**loud) < SPEAKING_RELEASE)
        .map(|(id, _)| id.clone())
        .collect();
    (local, participants)
}

/// Earliest `Instant` when any currently active speaker will fall silent if no
/// newer loud window arrives.
fn next_speaking_release(activity: &VoiceActivity, now: Instant) -> Option<Instant> {
    activity
        .local
        .into_iter()
        .chain(activity.participants.values().copied())
        .filter(|loud| now.saturating_duration_since(*loud) < SPEAKING_RELEASE)
        .map(|loud| loud + SPEAKING_RELEASE)
        .min()
}

pub struct Voice {
    pub state: CallState,
    pub participants: Vec<Participant>,
    pub session_started_at: Option<u64>,
    pub self_id: String,
    pub error: Option<String>,
    pub diagnostics: Option<(media::Diagnostics, Instant)>,
    pub join_times: Option<JoinTimes>,
    pub activity: VoiceActivity,
    /// Active speaking set pushed by the call worker only when it changes.
    live_speaking: Option<SpeakingSet>,
    speaking_rev: u64,
    /// True while a UI surface is displaying connection diagnostics.
    watch_diagnostics: Arc<AtomicBool>,
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<(String, String)>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
    pub preferences: Preferences,
    pub device_error: Option<String>,
    pub refreshing_devices: bool,
    pub microphone: MicrophoneState,
    pub microphone_error: Option<String>,
    pub input_meter: VecDeque<f32>,
    pub natural_waveform: Vec<u8>,
    pub enhanced_waveform: Vec<u8>,
    pending_mic_play: Option<(bool, f32)>,
    pub speaker_testing: bool,
    pub speaker_failed: bool,
    pub active_space: Option<String>,
    /// The call is a DM's (`join_direct`), named by its person or group.
    pub direct: bool,
    /// When your DM call started ringing the others, while nobody has joined
    /// it; see [`Voice::ring_status`].
    ring: Option<Instant>,
    /// Next scheduled outgoing ring pulse while `ring` is still calling.
    ring_next_sound: Option<Instant>,
    /// Whether the one-shot no-answer chime has played for the current ring.
    ring_no_answer_played: bool,
    /// Whether this call's ring was decided: it rings only when you joined it
    /// empty, and stops for good once someone joins.
    ring_decided: bool,
    /// The call's input went away and none replaced it: the call is muted
    /// and shows [`MICROPHONE_DISCONNECTED`] until an input opens again.
    pub microphone_lost: bool,
    /// When this call last replaced a lost input (or opened one to unmute).
    input_reopened: Option<Instant>,
    /// What the call shares at; None out of a call or from an API without
    /// screen sharing.
    pub share_settings: Option<ShareSettings>,
    /// Your screen share.
    pub share: Option<OwnShare>,
    /// Why a share stopped or was refused, or that it has no sound.
    pub share_notice: Option<String>,
    /// People whose screen share this call pulls (click to watch).
    pub watching: BTreeSet<String>,
    /// The listed device that was the system default when the call opened
    /// the default, so its leaving the list can be noticed.
    call_default_input: Option<String>,
    /// Moves the call's capture to an input (`None`: the system default)
    /// with nothing to fall back to. Tests stand in for the hardware.
    replace_input: fn(&JoinControl, Option<&str>) -> Result<(), String>,
    microphone_generation: u64,
    microphone_control: Option<MicTestControl>,
    microphone_commands: Option<Sender<MicCommand>>,
    /// Input device GUID the active `MicTest` loopback was opened with.
    microphone_input: Option<String>,
    meter_sampled: Option<Instant>,
    prepare_at: Option<Instant>,
    natural_ended: bool,
    playback_stopped: bool,
    prepare_seq: u64,
    speaker_generation: u64,
    speaker_control: Option<SpeakerTestControl>,
    device_request: u64,
    participant_playback: BTreeMap<String, TrackPlayback>,
    snapshot_revision: Option<u64>,
    base: Url,
    control: Option<JoinControl>,
    commands: Option<Sender<Operation>>,
    events: Sender<Report>,
    incoming: Receiver<Report>,
    repaint: Repaint,
    heard: Heard,
    sound: Option<VoiceSound>,
}

enum Operation {
    Mute(bool),
    Deafen(bool),
    Watch(String, bool),
    Share { source: ShareSource, audio: bool },
    StopShare,
    ConfirmShare,
    PollDiagnostics,
}

enum Report {
    Connected(u64, String, Vec<(String, String)>, Vec<(String, String)>),
    Roster(u64, Snapshot),
    Gateway(u64, media_gateway::Event),
    Failed(u64, VoiceError),
    Changed(u64, Result<(), VoiceError>),
    Diagnostics(u64, media::Diagnostics),
    Timing(u64, JoinTimes),
    Activity(u64, VoiceActivity, SpeakingSet),
    Devices(
        u64,
        Result<media::AudioDevices, String>,
        Option<String>,
        Option<String>,
    ),
    /// The unmuted call's input could not be opened.
    InputLost(u64),
    /// The call's inputs and the system default's name, when either changed.
    Inputs(u64, Vec<Input>, Option<String>),
    Microphone(u64, Result<MicrophoneState, String>),
    MicWaveforms(u64, Vec<u8>, Vec<u8>),
    MicPlayed(u64, Recorded),
    MicPrepared(u64, u64, Recorded),
    SpeakerFailed(u64),
    ShareSettings(u64, Option<ShareSettings>),
    /// Your share is live (`Ok(Some(has_audio))`), or picker dismissed (`Ok(None)`).
    Shared(u64, Result<Option<bool>, VoiceError>),
    /// Your shared screen or window went away and the share stopped.
    ShareEnded(u64),
    ShareConfirmed(u64, Result<(), VoiceError>),
}

impl Voice {
    /// Whether connection details can be opened (an active call or cached stats).
    pub fn connection_details_available(&self) -> bool {
        self.diagnostics.is_some()
            || matches!(
                self.state.phase,
                Phase::Connected(_) | Phase::Reconnecting(_)
            )
    }

    /// Enables or disables 3 s WebRTC connection diagnostics polling while
    /// the Connection details view is open.
    pub fn set_watching_diagnostics(&self, watching: bool) {
        let prev = self.watch_diagnostics.swap(watching, Ordering::AcqRel);
        if watching
            && !prev
            && let Some(commands) = &self.commands
        {
            let _ = commands.send(Operation::PollDiagnostics);
        }
    }

    pub fn audio_processing_report(&self) -> Option<serde_json::Value> {
        let stats = self.control.as_ref()?.audio_processing_diagnostics()?;
        Some(serde_json::json!({
            "engine": stats.engine,
            "processedHops": stats.processed_hops,
            "meanProcessingMs": if stats.processed_hops == 0 { 0.0 } else {
                stats.total_processing_us as f64 / stats.processed_hops as f64 / 1000.0
            },
            "maxProcessingMs": stats.max_processing_us as f64 / 1000.0,
            "hopBudgetMs": 10,
            "fallbackCount": stats.fallback_count,
        }))
    }

    pub fn new(base: Url, repaint: Repaint) -> Self {
        let (events, incoming) = mpsc::channel();
        Self {
            state: CallState::default(),
            participants: vec![],
            session_started_at: None,
            self_id: String::new(),
            error: None,
            diagnostics: None,
            join_times: None,
            activity: VoiceActivity::default(),
            live_speaking: None,
            speaking_rev: 0,
            watch_diagnostics: Arc::new(AtomicBool::new(false)),
            inputs: vec![],
            outputs: vec![],
            default_input: None,
            default_output: None,
            preferences: Preferences::default(),
            device_error: None,
            refreshing_devices: false,
            microphone: MicrophoneState::Idle,
            microphone_error: None,
            input_meter: VecDeque::from(vec![0.0; INPUT_METER_BARS]),
            natural_waveform: Vec::new(),
            enhanced_waveform: Vec::new(),
            pending_mic_play: None,
            speaker_testing: false,
            speaker_failed: false,
            microphone_lost: false,
            input_reopened: None,
            share_settings: None,
            share: None,
            share_notice: None,
            watching: BTreeSet::new(),
            call_default_input: None,
            replace_input: JoinControl::replace_lost_input,
            microphone_generation: 0,
            microphone_control: None,
            microphone_commands: None,
            microphone_input: None,
            meter_sampled: None,
            prepare_at: None,
            natural_ended: false,
            playback_stopped: false,
            prepare_seq: 0,
            speaker_generation: 0,
            speaker_control: None,
            device_request: 0,
            participant_playback: BTreeMap::new(),
            snapshot_revision: None,
            base,
            control: None,
            commands: None,
            events,
            incoming,
            repaint,
            active_space: None,
            direct: false,
            ring: None,
            ring_next_sound: None,
            ring_no_answer_played: false,
            ring_decided: false,
            heard: Heard::default(),
            sound: None,
        }
    }

    pub fn join(
        &mut self,
        context: CallContext,
        space: Option<String>,
        token: Option<String>,
        name: String,
        join_started_at: u64,
        session_started_at: Option<u64>,
    ) {
        let scoped = space.is_some();
        self.start(
            context,
            space,
            scoped,
            token,
            name,
            join_started_at,
            session_started_at,
        );
    }

    /// Joins a DM's call: the DM's own voice room, on the same per-channel
    /// media API as a space channel, with no space around it.
    pub fn join_direct(
        &mut self,
        context: CallContext,
        token: String,
        name: String,
        join_started_at: u64,
        session_started_at: Option<u64>,
    ) {
        self.start(
            context,
            None,
            true,
            Some(token),
            name,
            join_started_at,
            session_started_at,
        );
        self.direct = self.control.is_some();
    }

    /// The call to join again after a restart to update: the one you are
    /// in or joining, not one that failed.
    pub fn rejoin(&self) -> Option<crate::updates::Rejoin> {
        if matches!(self.state.phase, Phase::Idle | Phase::Failed(_)) {
            return None;
        }
        let channel = self.state.active_channel()?.to_owned();
        let space = (!self.direct).then(|| self.active_space.clone()).flatten();
        Some(crate::updates::Rejoin::new(space, channel))
    }

    /// The call's name: `#channel`, or a DM call's person or group.
    pub fn call_title(context: &CallContext, direct: bool) -> String {
        if direct {
            context.channel_name.clone()
        } else {
            format!("#{}", context.channel_name)
        }
    }

    /// A space channel's call (`scoped`, with `space`), a DM's (`scoped`
    /// without one) or the demo's.
    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        context: CallContext,
        space: Option<String>,
        scoped: bool,
        token: Option<String>,
        name: String,
        join_started_at: u64,
        session_started_at: Option<u64>,
    ) {
        let started = Instant::now();
        self.leave();
        let token = token.filter(|_| scoped);
        let api = match MediaApi::new(
            &self.base,
            scoped.then_some(context.channel_id.as_str()),
            token.clone(),
        ) {
            Ok(api) => api,
            Err(detail) => {
                self.error = Some(detail);
                return;
            }
        };
        self.active_space = space.clone();
        let generation = self.state.join(context);
        self.listen();
        self.session_started_at = Some(session_started_at.unwrap_or(join_started_at));
        self.error = None;
        let control = JoinControl::new();
        if let Err(error) = control
            .set_local_audio(self.state.audio.muted, self.state.audio.deafened)
            .and_then(|()| {
                control.set_participant_playback_preferences(
                    self.preferences.master_percent,
                    &BTreeMap::new(),
                )
            })
            .and_then(|()| {
                control.set_input_processing(
                    self.preferences.input_percent,
                    self.preferences.processing_strength,
                )
            })
        {
            self.leave();
            self.error = Some(error);
            return;
        }
        self.control = Some(control.clone());
        let (sender, receiver) = mpsc::channel();
        self.commands = Some(sender);
        let events = self.events.clone();
        let repaint = self.repaint.clone();
        let base = self.base.clone();
        let audio_intent = self.state.audio;
        let input = self.preferences.input.clone();
        let output = self.preferences.output.clone();
        let channel_id = scoped.then(|| self.state.active_channel().unwrap().to_owned());
        let watch_diagnostics = self.watch_diagnostics.clone();
        std::thread::spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    report(
                        &events,
                        &repaint,
                        Report::Failed(generation, VoiceError::Local(error.to_string())),
                    );
                    return;
                }
            };
            // Live updates open as soon as the server admits the join, alongside
            // the microphone and transport rather than after them.
            let (gateway_events, gateway_incoming) = mpsc::channel();
            let opened = Arc::new(Mutex::new(None));
            {
                let (base, token, channel_id, opened) = (
                    base.clone(),
                    token.clone(),
                    channel_id.clone(),
                    opened.clone(),
                );
                let gateway_events = gateway_events.clone();
                control.on_issued(move |media_token| {
                    let gateway = media_gateway::spawn(
                        &base,
                        token,
                        media_token.into(),
                        channel_id,
                        generation,
                        gateway_events,
                    );
                    if let Ok(mut opened) = opened.lock() {
                        *opened = Some(gateway);
                    }
                });
            }
            let opened = move || opened.lock().ok().and_then(|mut opened| opened.take());
            let session = runtime.block_on(NativeSession::join(
                api,
                &name,
                audio_intent,
                input.as_deref(),
                output.as_deref(),
                &control,
                Some(join_started_at),
            ));
            let mut session = match session {
                Ok(session) => session,
                Err(error) => {
                    if let Some(gateway) = opened() {
                        gateway.stop();
                    }
                    if !matches!(&error, VoiceError::Local(detail) if detail == "voice join cancelled")
                    {
                        report(&events, &repaint, Report::Failed(generation, error));
                    }
                    return;
                }
            };
            let gateway = opened().unwrap_or_else(|| {
                media_gateway::spawn(
                    &base,
                    token,
                    session.media_token().into(),
                    channel_id,
                    generation,
                    gateway_events,
                )
            });
            if control.is_cancelled() {
                gateway.stop();
                session.leave();
                return;
            }
            let mut ready = false;
            let mut gateway_ready = false;
            let mut roster_ready = false;
            let timing = session.join_timing();
            let mut roster_at = None;
            // The last roster polled, so a poll that finds what it found
            // before (the usual case) neither sends nor repaints.
            let mut polled: Option<Snapshot> = None;
            let mut next_snapshot = Instant::now();
            let mut next_diagnostics = Instant::now();
            let mut speaking: SpeakingSet = (false, BTreeSet::new());
            let mut last_activity_rev = 0_u64;
            let mut speaking_expires_at: Option<Instant> = None;
            let mut inputs = None;
            let mut next_inputs = Instant::now();
            let mut next_turn = session
                .turn_refresh_delay()
                .map(|delay| Instant::now() + delay);
            // A share's capture, while its picker or first frame is pending.
            let mut capturing: Option<
                tokio::task::JoinHandle<Result<Option<media::CapturedShare>, VoiceError>>,
            > = None;
            while !control.is_cancelled() {
                while let Ok(event) = gateway_incoming.try_recv() {
                    if !ready {
                        match event {
                            media_gateway::Event::Online { .. } => gateway_ready = true,
                            media_gateway::Event::Offline { .. } => gateway_ready = false,
                            // The gateway pushes the roster before confirming the
                            // subscription, so that roster is as good as a poll.
                            media_gateway::Event::Snapshot { .. } => {
                                roster_ready = true;
                                roster_at.get_or_insert_with(Instant::now);
                            }
                            media_gateway::Event::AccessDenied { .. } => {}
                        }
                    }
                    let denied = matches!(event, media_gateway::Event::AccessDenied { .. });
                    report(&events, &repaint, Report::Gateway(generation, event));
                    if denied {
                        control.cancel();
                        break;
                    }
                    next_snapshot = Instant::now();
                }
                if control.is_cancelled() {
                    break;
                }
                // Until the call is ready, check its readiness promptly.
                let wait = Duration::from_millis(if ready { 100 } else { 25 });
                if capturing.as_ref().is_some_and(|task| task.is_finished()) {
                    let captured = runtime
                        .block_on(capturing.take().unwrap())
                        .unwrap_or_else(|_| Err("Your screen couldn't be captured.".into()));
                    let result = match captured {
                        Ok(Some(captured)) => {
                            runtime.block_on(session.publish_share(captured)).map(Some)
                        }
                        Ok(None) => Ok(None),
                        Err(error) => Err(error),
                    };
                    // A provider failure removed you from the call on the
                    // server; the next roster poll finds that and ends it.
                    report(&events, &repaint, Report::Shared(generation, result));
                    next_snapshot = Instant::now();
                }
                if session.share_ended() {
                    let _ = runtime.block_on(session.stop_share());
                    report(&events, &repaint, Report::ShareEnded(generation));
                }
                match receiver.recv_timeout(wait) {
                    Ok(Operation::Watch(participant, watching)) => {
                        session.set_watching(&participant, watching);
                        next_snapshot = Instant::now();
                    }
                    Ok(Operation::Share { source, audio }) => {
                        if let Some(settings) = session.share_settings()
                            && capturing.is_none()
                        {
                            capturing = Some(runtime.spawn(NativeSession::capture_share(
                                settings,
                                source,
                                audio,
                                control.clone(),
                            )));
                        }
                    }
                    Ok(Operation::ConfirmShare) => {
                        let result = runtime.block_on(session.confirm_share());
                        report(
                            &events,
                            &repaint,
                            Report::ShareConfirmed(generation, result),
                        );
                    }
                    Ok(Operation::StopShare) => {
                        // A capture still waiting on its picker is dropped too.
                        if let Some(task) = capturing.take() {
                            task.abort();
                        }
                        if let Err(error) = runtime.block_on(session.stop_share()) {
                            if error.terminal() {
                                control.cancel();
                            }
                            report(&events, &repaint, Report::Failed(generation, error));
                        }
                        next_snapshot = Instant::now();
                    }
                    Ok(Operation::PollDiagnostics) => {
                        next_diagnostics = Instant::now();
                    }
                    Ok(command) => {
                        let result = match command {
                            Operation::Mute(value) => runtime.block_on(session.set_muted(value)),
                            Operation::Deafen(value) => {
                                runtime.block_on(session.set_deafened(value))
                            }
                            _ => Ok(()),
                        };
                        let result = result.and_then(|()| {
                            control.enforce_local_audio().map_err(VoiceError::Local)
                        });
                        let terminal = result.as_ref().is_err_and(|error| error.terminal());
                        if terminal {
                            control.cancel();
                        }
                        report(&events, &repaint, Report::Changed(generation, result));
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if control.is_cancelled() {
                    break;
                }
                if session.transport_failed() {
                    control.cancel();
                    report(
                        &events,
                        &repaint,
                        Report::Failed(
                            generation,
                            VoiceError::Local(
                                "Voice transport ended. Join again to reconnect.".into(),
                            ),
                        ),
                    );
                    break;
                }
                // Keep renewing the call lease even while waiting for the
                // gateway socket to finish reconnecting during a rollout.
                if Instant::now() >= next_snapshot {
                    match runtime.block_on(session.snapshot()) {
                        Ok(snapshot) => {
                            roster_ready = true;
                            roster_at.get_or_insert_with(Instant::now);
                            // Without a revision the UI can't order it against
                            // gateway snapshots, so it always goes.
                            if snapshot.revision.is_none() || polled.as_ref() != Some(&snapshot) {
                                polled = Some(snapshot.clone());
                                report(&events, &repaint, Report::Roster(generation, snapshot));
                            }
                        }
                        Err(error) => {
                            if error.terminal() {
                                control.cancel();
                            }
                            report(&events, &repaint, Report::Failed(generation, error));
                        }
                    }
                    next_snapshot = Instant::now() + Duration::from_secs(3);
                }
                if !control.is_cancelled() && next_turn.is_some_and(|next| Instant::now() >= next) {
                    match runtime.block_on(session.renew_turn()) {
                        Ok(delay) => next_turn = Some(Instant::now() + delay),
                        Err(error) => {
                            if error.terminal() {
                                control.cancel();
                            }
                            report(&events, &repaint, Report::Failed(generation, error));
                            next_turn = Some(Instant::now() + Duration::from_secs(5));
                        }
                    }
                }
                if !ready && roster_ready && gateway_ready && !control.is_cancelled() {
                    match control.activate() {
                        Ok(()) => {
                            ready = true;
                            if let (Some(timing), Some(roster_at)) = (timing, roster_at) {
                                let ms = |from: Instant, to: Instant| {
                                    to.saturating_duration_since(from).as_secs_f64() * 1_000.0
                                };
                                let times = JoinTimes {
                                    joined_ms: ms(started, Instant::now()),
                                    session_ms: ms(started, timing.published),
                                    transport_ms: ms(timing.published, timing.connected),
                                    ice_ms: timing
                                        .ice_connected
                                        .map(|ice| ms(timing.published, ice)),
                                    roster_ms: ms(timing.connected, roster_at),
                                };
                                report(&events, &repaint, Report::Timing(generation, times));
                            }
                            report(
                                &events,
                                &repaint,
                                Report::Connected(
                                    generation,
                                    session.self_id().into(),
                                    session.input_devices(),
                                    session.output_devices(),
                                ),
                            );
                            report(
                                &events,
                                &repaint,
                                Report::ShareSettings(generation, session.share_settings()),
                            );
                        }
                        Err(error) => {
                            control.cancel();
                            report(
                                &events,
                                &repaint,
                                Report::Failed(generation, VoiceError::Local(error)),
                            );
                        }
                    }
                }
                if ready && !control.is_cancelled() {
                    let rev = control.activity_revision();
                    let now = Instant::now();
                    let any_speaking = speaking.0 || !speaking.1.is_empty();
                    let expired = speaking_expires_at.is_some_and(|at| now >= at);
                    if rev != last_activity_rev || (any_speaking && expired) {
                        last_activity_rev = rev;
                        let current = control.voice_activity();
                        let next_speaking = active_speaking(&current, now);
                        speaking_expires_at = next_speaking_release(&current, now);
                        if next_speaking != speaking {
                            speaking = next_speaking.clone();
                            report(
                                &events,
                                &repaint,
                                Report::Activity(generation, current, next_speaking),
                            );
                        }
                    }
                }
                if control.take_capture_failure() {
                    report(&events, &repaint, Report::InputLost(generation));
                }
                // Nothing tells a native call that its input was unplugged,
                // so it watches the device list for it.
                if ready && !control.is_cancelled() && Instant::now() >= next_inputs {
                    let devices = session.input_devices();
                    let current = (default_input_name(&devices), devices);
                    if inputs.as_ref() != Some(&current) {
                        inputs = Some(current.clone());
                        report(
                            &events,
                            &repaint,
                            Report::Inputs(generation, current.1, current.0),
                        );
                    }
                    next_inputs = Instant::now() + Duration::from_secs(4);
                }
                if ready
                    && !control.is_cancelled()
                    && watch_diagnostics.load(Ordering::Acquire)
                    && Instant::now() >= next_diagnostics
                {
                    if let Ok(Ok(stats)) = runtime.block_on(async {
                        tokio::time::timeout(Duration::from_secs(2), session.diagnostics()).await
                    }) {
                        report(&events, &repaint, Report::Diagnostics(generation, stats));
                    }
                    next_diagnostics = Instant::now() + Duration::from_secs(3);
                }
            }
            if let Some(task) = capturing.take() {
                task.abort();
            }
            gateway.stop();
            session.leave();
            // The loop also ends when the media side gives up on its own (a
            // capture peer that could not reopen, a closed transport). Without
            // this the window kept showing "Connected" to a dead call. After
            // the user leaves, the generation has moved on and this is ignored.
            report(
                &events,
                &repaint,
                Report::Failed(
                    generation,
                    VoiceError::Local("Voice disconnected. Join again to reconnect.".into()),
                ),
            );
        });
    }

    pub fn leave(&mut self) {
        if let Some(control) = self.control.take() {
            control.cancel();
        }
        self.stop_mic_test();
        self.commands = None;
        self.active_space = None;
        self.direct = false;
        self.ring = None;
        self.ring_next_sound = None;
        self.ring_no_answer_played = false;
        self.ring_decided = false;
        self.participants.clear();
        self.snapshot_revision = None;
        self.session_started_at = None;
        self.self_id.clear();
        self.diagnostics = None;
        self.join_times = None;
        self.activity = VoiceActivity::default();
        self.live_speaking = None;
        self.speaking_rev = self.speaking_rev.wrapping_add(1);
        self.participant_playback.clear();
        self.clear_lost_microphone();
        self.input_reopened = None;
        self.share_settings = None;
        self.share = None;
        self.share_notice = None;
        self.watching.clear();
        self.call_default_input = None;
        self.state.leave_now();
        self.listen();
    }

    /// Your DM call's ringing, once you started it: "Calling…" until someone
    /// joins, then "No answer" once it stops ringing them
    /// ([`crate::calls::RING_FOR`]); you can hang up or keep waiting. `None`
    /// once anyone joins, and for a call someone was already in.
    pub fn ring_status(&self, now: Instant) -> Option<&'static str> {
        let at = self.ring?;
        Some(
            if now.saturating_duration_since(at) < crate::calls::RING_FOR {
                CALLING
            } else {
                NO_ANSWER
            },
        )
    }

    /// The outgoing ring pulse or one-shot no-answer chime due at `now`,
    /// advancing the schedule. Silent while deafened or not connected.
    pub fn poll_ring_sound(&mut self, now: Instant) -> Option<VoiceSound> {
        let at = self.ring?;
        if !matches!(self.state.phase, Phase::Connected(_)) || self.state.audio.deafened {
            return None;
        }
        if now.saturating_duration_since(at) >= crate::calls::RING_FOR {
            self.ring_next_sound = None;
            if !self.ring_no_answer_played {
                self.ring_no_answer_played = true;
                return Some(VoiceSound::NoAnswer);
            }
            return None;
        }
        if self.ring_next_sound.is_some_and(|next| now >= next) {
            self.ring_next_sound = Some(now + Duration::from_millis(3_200));
            return Some(VoiceSound::Ring);
        }
        None
    }

    /// How long until the next outgoing ring pulse or no-answer timeout at `now`.
    pub fn until_next_ring_sound(&self, now: Instant) -> Option<Duration> {
        let at = self.ring?;
        if !matches!(self.state.phase, Phase::Connected(_)) || self.ring_no_answer_played {
            return None;
        }
        let end = at + crate::calls::RING_FOR;
        let until_end = end.saturating_duration_since(now);
        match self.ring_next_sound {
            Some(next) if !self.state.audio.deafened => {
                Some(next.saturating_duration_since(now).min(until_end))
            }
            _ => Some(until_end),
        }
    }

    /// The chime the latest updates call for, once; clients play it.
    pub fn take_sound(&mut self) -> Option<VoiceSound> {
        self.sound.take()
    }

    fn listen(&mut self) {
        let heard = Heard {
            joining: matches!(self.state.phase, Phase::Joining(_)),
            connected: matches!(self.state.phase, Phase::Connected(_)),
            in_call: matches!(
                self.state.phase,
                Phase::Connected(_) | Phase::Reconnecting(_)
            ),
            self_id: self.self_id.clone(),
            others: self
                .participants
                .iter()
                .filter(|participant| participant.id != self.self_id)
                .map(|participant| participant.id.clone())
                .collect(),
        };
        // Decide once your own roster has arrived, so joining a call someone
        // is already in never shows "Calling…".
        if self.direct
            && heard.connected
            && self.participants.iter().any(|p| p.id == self.self_id)
            && !self.ring_decided
        {
            self.ring_decided = true;
            if heard.others.is_empty() {
                let now = Instant::now();
                self.ring = Some(now);
                self.ring_next_sound = Some(now + Duration::from_secs(1));
                self.ring_no_answer_played = false;
            } else {
                self.ring = None;
                self.ring_next_sound = None;
                self.ring_no_answer_played = false;
            }
        } else if !heard.others.is_empty() {
            self.ring = None;
            self.ring_next_sound = None;
            self.ring_no_answer_played = false;
        }
        if let Some(sound) = voice_sound(&self.heard, &heard, self.state.audio.deafened) {
            self.sound = Some(sound);
        }
        self.heard = heard;
    }

    /// The input an unmuted call captures went away: it could not be opened
    /// or it left the device list. The system default is opened in its place
    /// once. If that fails, or it is that replacement going within the
    /// recovery window, the call stays connected but muted, as if the user
    /// had muted.
    fn input_lost(&mut self, now: Instant) {
        let Some(control) = self.control.clone() else {
            return;
        };
        if self.state.audio.muted {
            return;
        }
        // The choice that led here can never reopen.
        self.preferences.input = None;
        self.track_default_input();
        if may_reopen_input(self.input_reopened, now)
            && (self.replace_input)(&control, None).is_ok()
        {
            self.input_reopened = Some(now);
            return;
        }
        self.microphone_lost = true;
        self.error = Some(MICROPHONE_DISCONNECTED_DETAIL.into());
        self.command(VoiceOperation::Mute(true));
    }

    /// Remembers which listed device is the system default, for a call that
    /// captures the default from here on.
    fn track_default_input(&mut self) {
        self.call_default_input = self.default_input.clone().filter(|name| {
            self.control.is_some() && self.inputs.iter().any(|(_, listed)| listed == name)
        });
    }

    /// Unmuting a lost microphone opens an input first. Whether the unmute
    /// may go ahead: without an input the call stays muted and says why.
    fn open_lost_input(&mut self, now: Instant) -> bool {
        if !self.microphone_lost {
            return true;
        }
        if let Some(control) = &self.control
            && (self.replace_input)(control, None).is_err()
        {
            self.error = Some(MICROPHONE_DISCONNECTED_DETAIL.into());
            return false;
        }
        self.clear_lost_microphone();
        // If this input fails as it starts, the call mutes again.
        self.input_reopened = Some(now);
        true
    }

    /// The loss is over (an input opened, another was chosen, or the call
    /// ended): its message goes with it.
    fn clear_lost_microphone(&mut self) {
        self.microphone_lost = false;
        if self.error.as_deref() == Some(MICROPHONE_DISCONNECTED_DETAIL) {
            self.error = None;
        }
    }

    /// The input list changed. A remembered input that is no longer in it is
    /// forgotten, since it could never open, and a call capturing an input
    /// that has gone recovers.
    fn inputs_changed(&mut self, now: Instant) {
        let gone = input_gone(
            self.preferences.input.as_deref(),
            self.call_default_input.as_deref(),
            &self.inputs,
        );
        if !gone {
            if self.call_default_input.is_none() {
                self.track_default_input();
            }
            return;
        }
        if self.control.is_some() && !self.state.audio.muted {
            return self.input_lost(now);
        }
        self.track_default_input();
        // Muted or not in a call: the next unmute or join opens the default.
        if self.preferences.input.take().is_some()
            && let Some(control) = &self.control
        {
            let _ = (self.replace_input)(control, None);
        }
    }

    pub fn start_mic_test(&mut self) {
        // Reuse the already-connected loopback session on "Record again" when the
        // input device hasn't changed, avoiding the jarring "Connecting…" flash.
        if matches!(
            self.microphone,
            MicrophoneState::Ready(_)
                | MicrophoneState::Playing { .. }
                | MicrophoneState::Processing(_)
        ) && self.microphone_input == self.preferences.input
            && let (Some(control), Some(sender)) =
                (&self.microphone_control, &self.microphone_commands)
        {
            control.stop_playback_nonblocking();
            control.reset_finish_recording();
            let gain = self.preferences.input_percent;
            let strength = self.preferences.processing_strength;
            if sender.send(MicCommand::RecordAgain(gain, strength)).is_ok() {
                self.prepare_at = None;
                self.natural_ended = false;
                self.playback_stopped = false;
                self.pending_mic_play = None;
                self.prepare_seq = self.prepare_seq.wrapping_add(1);
                self.natural_waveform.clear();
                self.enhanced_waveform.clear();
                self.microphone_error = None;
                self.microphone = MicrophoneState::Recording(Instant::now());
                return;
            }
        }
        self.stop_mic_test();
        self.microphone_error = None;
        if let Some(control) = &self.control
            && let Err(error) = control.suspend_for_mic_test()
        {
            self.microphone_error = Some(error);
            return;
        }
        let control = MicTestControl::new();
        self.microphone_control = Some(control.clone());
        self.microphone = MicrophoneState::Preparing;
        self.microphone_input = self.preferences.input.clone();
        let generation = self.microphone_generation;
        let (sender, receiver) = mpsc::channel();
        self.microphone_commands = Some(sender);
        let events = self.events.clone();
        let repaint = self.repaint.clone();
        let input = self.preferences.input.clone();
        let output = self.preferences.output.clone();
        let gain = self.preferences.input_percent;
        let strength = self.preferences.processing_strength;
        std::thread::spawn(move || {
            let send = |state| report(&events, &repaint, Report::Microphone(generation, state));
            let done = |event| report(&events, &repaint, event);
            let result = (|| -> Result<(), String> {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                let mut test = runtime.block_on(MicTest::start(
                    control.clone(),
                    input.as_deref(),
                    output.as_deref(),
                ))?;
                send(Ok(MicrophoneState::Recording(Instant::now())));
                let recorded = |sample: &mic_test::MicSample| Recorded {
                    seconds: sample.natural.len() as f32 / sample.sample_rate as f32,
                    silent: !mic_test::audible(&sample.enhanced),
                };
                let waveforms = |sample: &mic_test::MicSample| {
                    let bars = crate::voice_note::WAVEFORM_BARS;
                    (
                        crate::voice_note::waveform(&sample.natural, bars),
                        crate::voice_note::waveform(&sample.enhanced, bars),
                    )
                };
                let first = runtime.block_on(test.record_with_processing(gain, strength))?;
                let mut current = recorded(first);
                let (nat, enh) = waveforms(first);
                done(Report::MicWaveforms(generation, nat, enh));
                send(Ok(MicrophoneState::Ready(current)));
                let mut queued: Option<MicCommand> = None;
                loop {
                    let command = match queued.take() {
                        Some(cmd) => cmd,
                        None => match receiver.recv() {
                            Ok(cmd) => cmd,
                            Err(_) => break,
                        },
                    };
                    match command {
                        MicCommand::Play(enhanced, volume, token) => {
                            runtime.block_on(test.play_prepared(enhanced, volume, token))?;
                            done(Report::MicPlayed(generation, current));
                        }
                        MicCommand::PlayFrom(enhanced, volume, token, fraction) => {
                            runtime.block_on(
                                test.play_prepared_from(enhanced, volume, token, fraction),
                            )?;
                            done(Report::MicPlayed(generation, current));
                        }
                        MicCommand::RecordAgain(gain, strength) => {
                            let sample = runtime.block_on(test.record_again(gain, strength))?;
                            current = recorded(sample);
                            let (nat, enh) = waveforms(sample);
                            done(Report::MicWaveforms(generation, nat, enh));
                            send(Ok(MicrophoneState::Ready(current)));
                        }
                        MicCommand::Prepare(mut seq, mut gain, mut strength) => {
                            // Coalesce any newer Prepare commands already queued so
                            // rapid slider drags never pile up stale work.
                            while let Ok(next) = receiver.try_recv() {
                                match next {
                                    MicCommand::Prepare(s, g, st) => {
                                        seq = s;
                                        gain = g;
                                        strength = st;
                                    }
                                    other => {
                                        queued = Some(other);
                                        break;
                                    }
                                }
                            }
                            let sample = runtime.block_on(test.reprocess(gain, strength))?;
                            current = recorded(sample);
                            let (nat, enh) = waveforms(sample);
                            done(Report::MicWaveforms(generation, nat, enh));
                            done(Report::MicPrepared(generation, seq, current));
                        }
                        MicCommand::SetOutput(guid) => {
                            test.set_output_guid(guid);
                        }
                    }
                }
                test.stop();
                Ok(())
            })();
            // Includes runtime/setup failures before MicTest owns cleanup.
            control.cancel();
            if let Err(error) = result {
                send(Err(error));
            }
        });
    }

    pub fn finish_mic_recording(&mut self) {
        if matches!(self.microphone, MicrophoneState::Recording(_)) {
            self.microphone = MicrophoneState::Finishing;
        }
        if let Some(control) = &self.microphone_control {
            control.finish_recording();
        }
    }

    pub fn mic_playback_progress(&self) -> f32 {
        self.microphone_control
            .as_ref()
            .map_or(0.0, MicTestControl::playback_progress)
    }

    pub fn mic_raw_level(&self) -> f32 {
        self.microphone_control
            .as_ref()
            .map_or(0.0, MicTestControl::input_level)
    }

    pub fn play_mic_sample(&mut self, enhanced: bool) {
        if let MicrophoneState::Ready(recorded) = self.microphone
            && !recorded.silent
            && let Some(sender) = &self.microphone_commands
            && let Some(control) = &self.microphone_control
            && sender
                .send(MicCommand::Play(
                    enhanced,
                    self.preferences.master_percent,
                    control.prepare_playback(),
                ))
                .is_ok()
        {
            self.playback_stopped = false;
            self.pending_mic_play = None;
            self.microphone = MicrophoneState::Playing { recorded, enhanced };
        }
    }

    /// Plays or seeks the recorded sample from `start_fraction` (`0.0..=1.0`).
    /// If another clip is currently playing, stops it first and starts the
    /// requested playback as soon as the worker finishes stopping.
    pub fn play_mic_sample_from(&mut self, enhanced: bool, start_fraction: f32) {
        let fraction = start_fraction.clamp(0.0, 0.99);
        match self.microphone {
            MicrophoneState::Ready(recorded) if !recorded.silent => {
                if let Some(sender) = &self.microphone_commands
                    && let Some(control) = &self.microphone_control
                    && sender
                        .send(MicCommand::PlayFrom(
                            enhanced,
                            self.preferences.master_percent,
                            control.prepare_playback(),
                            fraction,
                        ))
                        .is_ok()
                {
                    self.playback_stopped = false;
                    self.pending_mic_play = None;
                    self.microphone = MicrophoneState::Playing { recorded, enhanced };
                }
            }
            MicrophoneState::Playing { recorded, .. } if !recorded.silent => {
                self.pending_mic_play = Some((enhanced, fraction));
                if let Some(control) = &self.microphone_control {
                    control.stop_playback_for_seek(fraction);
                }
                self.playback_stopped = true;
            }
            _ => {}
        }
    }

    pub fn stop_mic_playback(&mut self) {
        if let Some(control) = &self.microphone_control {
            control.stop_playback_nonblocking();
        }
        self.playback_stopped = true;
        // Remain Playing until the worker acknowledges completion. Otherwise
        // the previous completion could overwrite a newly queued replay state.
    }

    /// Pauses active playback while the user drags the waveform scrubber,
    /// keeping the playhead at `fraction` until they release.
    pub fn pause_mic_playback_for_scrub(&mut self, fraction: f32) {
        self.pending_mic_play = None;
        if let Some(control) = &self.microphone_control {
            control.stop_playback_for_seek(fraction.clamp(0.0, 0.99));
        }
        self.playback_stopped = true;
    }

    /// Web plays natural as soon as recording ends, then enhanced once
    /// natural first plays to its end, and each newly prepared enhanced
    /// sample after that.
    fn played(&mut self, recorded: Recorded) {
        let stopped = std::mem::take(&mut self.playback_stopped);
        let pending = self.pending_mic_play.take();
        // A pending comparison stays Processing; its sample is replaced.
        let MicrophoneState::Playing { enhanced, .. } = self.microphone else {
            return;
        };
        self.microphone = MicrophoneState::Ready(recorded);
        if let Some((next_enhanced, start_fraction)) = pending {
            self.play_mic_sample_from(next_enhanced, start_fraction);
            return;
        }
        if !enhanced && !stopped && !self.natural_ended {
            self.natural_ended = true;
            self.play_mic_sample(true);
        }
    }

    fn prepared(&mut self, seq: u64, recorded: Recorded) {
        if seq != self.prepare_seq || self.prepare_at.is_some() {
            return;
        }
        self.microphone = MicrophoneState::Ready(recorded);
        if self.natural_ended && !recorded.silent {
            self.play_mic_sample(true);
        }
    }

    /// Latest levels, oldest first; flat while not recording.
    pub fn sample_input_meter(&mut self, now: Instant) {
        let recording = matches!(self.microphone, MicrophoneState::Recording(_));
        let Some(control) = self.microphone_control.as_ref().filter(|_| recording) else {
            self.meter_sampled = None;
            self.input_meter.iter_mut().for_each(|level| *level = 0.0);
            return;
        };
        if self
            .meter_sampled
            .is_some_and(|sampled| now.duration_since(sampled) < INPUT_METER_INTERVAL)
        {
            return;
        }
        self.meter_sampled = Some(now);
        // Web scales display separately from the recorded signal.
        let level = (control.input_level().sqrt() * 2.5).min(1.0);
        self.input_meter.pop_front();
        self.input_meter.push_back(level);
    }

    fn schedule_prepare(&mut self) {
        if matches!(
            self.microphone,
            MicrophoneState::Ready(_)
                | MicrophoneState::Playing { .. }
                | MicrophoneState::Processing(_)
        ) {
            self.prepare_at = Some(Instant::now() + PREPARE_DELAY);
            self.repaint.request_repaint_after(PREPARE_DELAY);
        }
    }

    fn send_due_prepare(&mut self, now: Instant) {
        let Some(due) = self.prepare_at else {
            return;
        };
        if now < due {
            self.repaint.request_repaint_after(due - now);
            return;
        }
        if let MicrophoneState::Playing { .. } = self.microphone {
            self.stop_mic_playback();
        }
        self.prepare_at = None;
        let recorded = match self.microphone {
            MicrophoneState::Ready(recorded)
            | MicrophoneState::Processing(recorded)
            | MicrophoneState::Playing { recorded, .. } => recorded,
            _ => return,
        };
        self.prepare_seq = self.prepare_seq.wrapping_add(1);
        let seq = self.prepare_seq;
        if let Some(sender) = &self.microphone_commands
            && sender
                .send(MicCommand::Prepare(
                    seq,
                    self.preferences.input_percent,
                    self.preferences.processing_strength,
                ))
                .is_ok()
        {
            self.microphone = MicrophoneState::Processing(recorded);
        }
    }

    pub fn start_speaker_test(&mut self) {
        self.stop_speaker_test();
        self.speaker_failed = false;
        let control = SpeakerTestControl::new(self.preferences.master_percent);
        self.speaker_control = Some(control.clone());
        self.speaker_testing = true;
        let generation = self.speaker_generation;
        let events = self.events.clone();
        let repaint = self.repaint.clone();
        let output = self.preferences.output.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let pcm = crate::speaker_test::speaker_test_pcm()
                    .ok_or("speaker test sound is unavailable")?;
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?
                    .block_on(mic_test::run_speaker_test(
                        control.clone(),
                        output.as_deref(),
                        &pcm,
                    ))
            })();
            if result.is_err() && !control.is_stopped() {
                report(&events, &repaint, Report::SpeakerFailed(generation));
            }
        });
    }

    pub fn stop_speaker_test(&mut self) {
        self.speaker_generation += 1;
        if let Some(control) = self.speaker_control.take() {
            control.stop();
        }
        self.speaker_testing = false;
    }

    pub fn stop_mic_test(&mut self) {
        self.microphone_generation += 1;
        self.prepare_at = None;
        self.natural_ended = false;
        self.playback_stopped = false;
        self.pending_mic_play = None;
        self.prepare_seq = self.prepare_seq.wrapping_add(1);
        self.natural_waveform.clear();
        self.enhanced_waveform.clear();
        if let Some(control) = self.microphone_control.take() {
            control.cancel_nonblocking();
            if let Some(call) = &self.control
                && let Err(error) = call.finish_mic_test()
            {
                call.cancel();
                self.microphone_error = Some(error);
            }
        }
        self.microphone_commands = None;
        self.microphone_input = None;
        self.microphone = MicrophoneState::Idle;
    }

    pub fn refresh_devices(&mut self) {
        if self.refreshing_devices {
            return;
        }
        self.refreshing_devices = true;
        self.device_error = None;
        self.device_request += 1;
        let request = self.device_request;
        let events = self.events.clone();
        let repaint = self.repaint.clone();
        std::thread::spawn(move || {
            let (devices, input, output) = system_devices();
            report(
                &events,
                &repaint,
                Report::Devices(request, devices, input, output),
            );
        });
    }

    /// Only this client's own call has levels; `muted` is the local mute for
    /// yourself and the roster's flag for others, as on web.
    pub fn speaking(&self, participant: &str, muted: bool, now: Instant) -> bool {
        if muted {
            return false;
        }
        if let Some((local, participants)) = &self.live_speaking {
            return if participant == self.self_id {
                *local
            } else {
                participants.contains(participant)
            };
        }
        let last_loud = if participant == self.self_id {
            self.activity.local
        } else {
            self.activity.participants.get(participant).copied()
        };
        speaking_at(last_loud, muted, now)
    }

    /// Monotonically incremented whenever the active speaking set changes.
    pub fn speaking_revision(&self) -> u64 {
        self.speaking_rev
    }

    /// When the next lit voice releases, so the UI repaints on time.
    pub fn next_speaking_release(&self, now: Instant) -> Option<Duration> {
        if self.live_speaking.is_some() {
            // The call worker pushes a fresh Report::Activity when a speaker
            // drops below the release window, so no UI timer is needed.
            return None;
        }
        self.activity
            .local
            .iter()
            .chain(self.activity.participants.values())
            .filter_map(|loud| (*loud + SPEAKING_RELEASE).checked_duration_since(now))
            .filter(|remaining| !remaining.is_zero())
            .min()
    }

    pub fn playback(&self, participant: &str) -> TrackPlayback {
        self.participant_playback
            .get(participant)
            .cloned()
            .unwrap_or(TrackPlayback {
                gain_percent: 100,
                muted: false,
            })
    }

    pub fn set_participant_playback(&mut self, participant: &str, playback: TrackPlayback) {
        if participant == self.self_id || !self.participants.iter().any(|p| p.id == participant) {
            return;
        }
        self.participant_playback.insert(
            participant.into(),
            TrackPlayback {
                gain_percent: playback.gain_percent.min(200),
                muted: playback.muted,
            },
        );
        self.apply_playback();
    }

    pub fn set_master_gain(&mut self, percent: u16) {
        self.preferences.master_percent = percent.min(200);
        if let Some(control) = &self.speaker_control {
            control.set_volume(self.preferences.master_percent);
        }
        if let Some(control) = &self.microphone_control {
            control.set_playback_volume(self.preferences.master_percent);
        }
        self.apply_playback();
    }

    pub fn set_input_processing(&mut self, percent: u16, strength: u8) {
        self.preferences.input_percent = percent.min(200);
        self.preferences.processing_strength = strength.min(100);
        self.schedule_prepare();
        if let Some(control) = &self.control
            && let Err(error) = control.set_input_processing(
                self.preferences.input_percent,
                self.preferences.processing_strength,
            )
        {
            self.leave();
            self.error = Some(error);
        }
    }

    fn apply_playback(&mut self) {
        if let Some(control) = &self.control
            && let Err(error) = control.set_participant_playback_preferences(
                self.preferences.master_percent,
                &self.participant_playback,
            )
        {
            self.leave();
            self.error = Some(error);
        }
    }

    fn roster(&mut self, snapshot: Snapshot) {
        // HTTP and gateway snapshots share a cursor; equal revisions may retry.
        if self
            .snapshot_revision
            .is_some_and(|latest| snapshot.revision.is_none_or(|revision| revision < latest))
        {
            return;
        }
        self.snapshot_revision = snapshot.revision;
        self.session_started_at = snapshot.session_started_at;
        self.participants = snapshot.participants;
        self.apply_playback();
        self.reconcile_share(Instant::now());
    }

    /// Keeps your share and the roster in agreement after missed responses,
    /// and forgets watching shares that ended (watching one again is a click).
    fn reconcile_share(&mut self, now: Instant) {
        let participants = &self.participants;
        self.watching
            .retain(|id| participants.iter().any(|p| &p.id == id && p.sharing()));
        if !matches!(self.state.phase, Phase::Connected(_)) {
            return;
        }
        let listed = self
            .participants
            .iter()
            .any(|p| p.id == self.self_id && p.sharing());
        match &self.share {
            // A stop whose response was lost.
            None if listed => self.send(Operation::StopShare),
            Some(OwnShare {
                published: Some(at),
                ..
            }) if !listed && now.saturating_duration_since(*at) > SHARE_ROSTER_GRACE => {
                self.stop_share(Some(SHARE_ENDED));
            }
            _ => {}
        }
    }

    fn send(&self, operation: Operation) {
        if let Some(sender) = &self.commands {
            let _ = sender.send(operation);
        }
    }

    /// People sharing their screen in your call, in roster order.
    pub fn sharers(&self) -> Vec<&Participant> {
        if !matches!(self.state.phase, Phase::Connected(_)) {
            return vec![];
        }
        self.participants
            .iter()
            .filter(|p| {
                if p.id == self.self_id {
                    self.share
                        .as_ref()
                        .is_some_and(|share| share.published.is_some())
                } else {
                    p.sharing()
                }
            })
            .collect()
    }

    /// Whether this call offers Share your screen.
    pub fn can_share(&self) -> bool {
        matches!(self.state.phase, Phase::Connected(_))
            && self.share_settings.is_some_and(|s| s.max_shares > 0)
    }

    /// The call has as many shares as it allows, none of them yours.
    pub fn shares_full(&self) -> bool {
        self.share.is_none()
            && self.sharers().len() >= self.share_settings.map_or(0, |s| s.max_shares) as usize
    }

    /// The share button's tooltip, as web words it.
    pub fn share_tooltip(&self) -> String {
        if self.share.is_some() {
            "Stop sharing".into()
        } else if self.shares_full() {
            match self.share_settings.map_or(0, |s| s.max_shares) {
                1 => "Someone is already sharing".into(),
                n => format!("{n} people are already sharing"),
            }
        } else {
            "Share your screen".into()
        }
    }

    /// Whether this computer can capture screen/app sound without echoing the call.
    pub fn supports_screen_audio(&self) -> bool {
        media::screen_share::supports_screen_audio()
    }

    /// The screens and windows this computer can share. Blocks briefly
    /// while the platform lists them.
    pub fn share_choices(&self) -> Vec<ShareChoice> {
        media::screen_share::share_choices()
    }

    /// Shares `source`; the share shows as pending until it is live.
    pub fn share_screen(&mut self, source: ShareSource, title: String, audio: bool) {
        if !self.can_share() || self.share.is_some() || self.shares_full() {
            return;
        }
        self.share_notice = None;
        self.share = Some(OwnShare {
            title,
            audio,
            published: None,
            check_at: None,
            check_deadline: None,
        });
        self.send(Operation::Share { source, audio });
    }

    /// Stops your screen share; the call and microphone carry on.
    pub fn stop_sharing(&mut self) {
        self.stop_share(None);
    }

    fn stop_share(&mut self, notice: Option<&str>) {
        if self.share.take().is_some() {
            self.send(Operation::StopShare);
        }
        self.share_notice = notice.map(str::to_owned);
    }

    /// Answers \u{201c}Still sharing?\u{201d} with Keep sharing.
    pub fn keep_sharing(&mut self) {
        if self
            .share
            .as_ref()
            .is_some_and(|share| share.published.is_some())
        {
            self.send(Operation::ConfirmShare);
        }
    }

    /// Starts pulling `participant`'s screen share and its sound.
    pub fn watch(&mut self, participant: &str) {
        if participant != self.self_id
            && self.sharers().iter().any(|p| p.id == participant)
            && self.watching.insert(participant.to_owned())
        {
            self.send(Operation::Watch(participant.to_owned(), true));
        }
    }

    /// Stops pulling `participant`'s screen share.
    pub fn unwatch(&mut self, participant: &str) {
        if self.watching.remove(participant) {
            self.send(Operation::Watch(participant.to_owned(), false));
        }
    }

    /// Stops watching every share, as when you leave the call's channel.
    pub fn unwatch_all(&mut self) {
        for id in std::mem::take(&mut self.watching) {
            self.send(Operation::Watch(id, false));
        }
    }

    /// The latest picture of a watched screen.
    pub fn screen_frame(&self, participant: &str) -> Option<ScreenFrame> {
        self.control.as_ref()?.screen_frame(participant)
    }

    /// The latest local preview picture of your own screen share.
    pub fn own_screen_frame(&self) -> Option<ScreenFrame> {
        self.control.as_ref()?.own_screen_frame()
    }

    /// The call's media, for a viewer that reads watched screens' pictures
    /// on its own (`JoinControl::screen_frame`).
    pub fn screen_control(&self) -> Option<JoinControl> {
        self.control.clone()
    }

    /// Shows \u{201c}Still sharing?\u{201d} on time and stops an unanswered share.
    fn tick_share(&mut self, now: Instant) {
        let Some(settings) = self.share_settings else {
            return;
        };
        let Some(share) = &mut self.share else {
            return;
        };
        if let Some(deadline) = share.check_deadline {
            if now >= deadline {
                self.stop_share(Some(SHARE_UNANSWERED));
                return;
            }
            self.repaint.request_repaint_after(deadline - now);
        } else if let Some(at) = share.check_at {
            if now >= at {
                let deadline = now + Duration::from_secs(settings.answer_within_seconds);
                share.check_deadline = Some(deadline);
                self.repaint.request_repaint_after(deadline - now);
            } else {
                self.repaint.request_repaint_after(at - now);
            }
        }
    }

    fn share_checked(&mut self, now: Instant) {
        let after =
            Duration::from_secs(self.share_settings.map_or(1_800, |s| s.check_after_seconds));
        if let Some(share) = &mut self.share {
            share.check_at = Some(now + after);
            share.check_deadline = None;
        }
    }

    pub fn revoke_channel(&mut self, id: &str) {
        if self.state.active_channel() == Some(id) {
            self.leave();
        }
    }

    pub fn revoke_space(&mut self, id: &str) {
        if self.active_space.as_deref() == Some(id) {
            self.leave();
        }
    }

    /// The call's space was renamed: its "channel / space" label follows.
    pub fn rename_space(&mut self, id: &str, name: &str) {
        if self.active_space.as_deref() != Some(id) {
            return;
        }
        if let Phase::Joining(context)
        | Phase::Connected(context)
        | Phase::Reconnecting(context)
        | Phase::Failed(context) = &mut self.state.phase
        {
            context.space_name = name.to_owned();
        }
    }

    fn select_device(&mut self, input: bool, guid: Option<String>) {
        if let Some(control) = &self.control {
            let result = match (input, guid.as_deref()) {
                // No input works to fall back to; a failed choice must not
                // end the call.
                (true, guid) if self.microphone_lost => (self.replace_input)(control, guid),
                (true, Some(guid)) => control.select_input(guid),
                (false, Some(guid)) => control.select_output(guid),
                (true, None) => control.select_default_input(),
                (false, None) => control.select_default_output(),
            };
            if let Err(error) = result {
                // The call stays up on the previous device when it can.
                if control.is_cancelled() {
                    self.leave();
                }
                self.device_error = Some(error);
                return;
            }
        }
        if input {
            self.preferences.input = guid;
            // Switching microphones invalidates any previous mic-test sample so
            // the user can immediately record on the newly chosen device.
            if matches!(
                self.microphone,
                MicrophoneState::Ready(_)
                    | MicrophoneState::Playing { .. }
                    | MicrophoneState::Processing(_)
            ) {
                self.stop_mic_test();
            }
            // Still muted, but the next unmute is an ordinary one.
            self.clear_lost_microphone();
            // "System default" now means whichever device is the default now.
            self.track_default_input();
        } else {
            self.preferences.output = guid.clone();
            if let Some(sender) = &self.microphone_commands {
                let _ = sender.send(MicCommand::SetOutput(guid));
            }
            // Web keeps a running speaker test playing on the new output.
            if self.speaker_testing {
                self.start_speaker_test();
            }
        }
        self.device_error = None;
    }

    /// A device menu's rows (`input`: microphones, else speakers): following
    /// the system default first, then every device it isn't right now, so
    /// that device is listed once. Each row is the preference it saves
    /// (`None`: the default) and its name, the default's when known.
    pub fn device_rows(&self, input: bool) -> Vec<(Option<String>, Option<String>)> {
        let (default, devices) = self.default_and_devices(input);
        let current = devices
            .iter()
            .position(|(_, name)| Some(name) == default.as_ref());
        std::iter::once((None, default.clone()))
            .chain(
                devices
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| Some(*k) != current)
                    .map(|(_, (id, name))| (Some(id.clone()), Some(name.clone()))),
            )
            .collect()
    }

    /// The `device_rows` row shown as chosen: a pin to the device the
    /// default is right now shows on the default's row. `None` while the
    /// saved device isn't connected.
    pub fn chosen_device_row(&self, input: bool) -> Option<usize> {
        let saved = if input {
            &self.preferences.input
        } else {
            &self.preferences.output
        };
        let rows = self.device_rows(input);
        rows.iter().position(|(id, _)| id == saved).or_else(|| {
            let (_, devices) = self.default_and_devices(input);
            devices
                .iter()
                .any(|(id, _)| Some(id) == saved.as_ref())
                .then_some(0)
        })
    }

    fn default_and_devices(&self, input: bool) -> (&Option<String>, &[(String, String)]) {
        if input {
            (&self.default_input, &self.inputs)
        } else {
            (&self.default_output, &self.outputs)
        }
    }

    pub fn command(&mut self, operation: VoiceOperation) {
        let active = matches!(
            self.state.phase,
            Phase::Joining(_) | Phase::Connected(_) | Phase::Reconnecting(_)
        );
        let was_muted = self.state.audio.muted;
        let was_deafened = self.state.audio.deafened;
        let command = match operation {
            VoiceOperation::Mute(value) => {
                if !value && !self.open_lost_input(Instant::now()) {
                    return;
                }
                self.state.audio.set_muted(value);
                Operation::Mute(value)
            }
            VoiceOperation::Deafen(value) => {
                self.state.audio.set_deafened(value);
                Operation::Deafen(value)
            }
            VoiceOperation::Input(guid) => return self.select_device(true, Some(guid)),
            VoiceOperation::Output(guid) => return self.select_device(false, Some(guid)),
            VoiceOperation::DefaultInput => return self.select_device(true, None),
            VoiceOperation::DefaultOutput => return self.select_device(false, None),
        };
        if active {
            if self.state.audio.deafened != was_deafened {
                self.sound = Some(if self.state.audio.deafened {
                    VoiceSound::Deafen
                } else {
                    VoiceSound::Undeafen
                });
            } else if self.state.audio.muted != was_muted {
                self.sound = Some(if self.state.audio.muted {
                    VoiceSound::Mute
                } else {
                    VoiceSound::Unmute
                });
            }
        }
        if let Some(control) = &self.control
            && let Err(error) =
                control.set_local_audio(self.state.audio.muted, self.state.audio.deafened)
        {
            self.error = Some(error);
            self.leave();
            return;
        }
        if let Some(sender) = &self.commands {
            let _ = sender.send(command);
        }
    }

    pub fn receive(&mut self) {
        self.receive_reports();
        self.listen();
    }

    fn receive_reports(&mut self) {
        while let Ok(report) = self.incoming.try_recv() {
            match report {
                Report::Connected(g, id, inputs, outputs) if self.state.connected(g) => {
                    self.self_id = id;
                    self.inputs = inputs;
                    self.outputs = outputs;
                }
                Report::Roster(g, snapshot) if g == self.state.generation => {
                    self.error = None;
                    self.roster(snapshot);
                }
                Report::Gateway(g, media_gateway::Event::Snapshot { snapshot, .. })
                    if g == self.state.generation =>
                {
                    self.error = None;
                    self.roster(snapshot);
                }
                Report::Gateway(g, media_gateway::Event::AccessDenied { detail, .. })
                    if g == self.state.generation =>
                {
                    self.leave();
                    self.error = Some(detail);
                }
                // The reason stays internal (web keeps it for diagnostics);
                // the person only needs to know the call is catching up.
                Report::Gateway(g, media_gateway::Event::Offline { .. })
                    if g == self.state.generation =>
                {
                    self.error = Some("Lost connection to voice. Reconnecting\u{2026}".into())
                }
                Report::Gateway(g, media_gateway::Event::Online { .. })
                    if g == self.state.generation =>
                {
                    self.error = None
                }
                Report::Failed(g, error) if g == self.state.generation => {
                    let joining = matches!(self.state.phase, Phase::Joining(_));
                    if error.terminal() || joining {
                        self.leave();
                    }
                    self.error = Some(if joining {
                        join_failure(&error.to_string())
                    } else {
                        error.to_string()
                    });
                }
                Report::Changed(g, Err(error)) if g == self.state.generation => {
                    if error.terminal() {
                        self.leave();
                    }
                    self.error = Some(error.to_string());
                }
                Report::Timing(g, times) if g == self.state.generation => {
                    self.join_times = Some(times);
                }
                Report::Diagnostics(g, stats) if g == self.state.generation => {
                    self.diagnostics = Some((stats, Instant::now()));
                }
                Report::Activity(g, activity, speaking) if g == self.state.generation => {
                    self.activity = activity;
                    self.live_speaking = Some(speaking);
                    self.speaking_rev = self.speaking_rev.wrapping_add(1);
                }
                Report::InputLost(g) if g == self.state.generation => {
                    self.input_lost(Instant::now());
                }
                Report::Inputs(g, inputs, default) if g == self.state.generation => {
                    if default.is_some() {
                        self.default_input = default;
                    }
                    self.inputs = inputs;
                    self.inputs_changed(Instant::now());
                }
                Report::Microphone(g, state) if g == self.microphone_generation => match state {
                    Ok(state) => {
                        let ready_clip = match state {
                            MicrophoneState::Ready(r)
                                if matches!(
                                    self.microphone,
                                    MicrophoneState::Recording(_) | MicrophoneState::Finishing
                                ) =>
                            {
                                Some(r)
                            }
                            _ => None,
                        };
                        self.microphone = state;
                        if let Some(clip) = ready_clip {
                            self.natural_ended = false;
                            if !clip.silent {
                                self.play_mic_sample(false);
                            }
                        }
                    }
                    Err(error) => {
                        self.stop_mic_test();
                        self.microphone_error = Some(error);
                    }
                },
                Report::MicWaveforms(g, natural, enhanced) if g == self.microphone_generation => {
                    self.natural_waveform = natural;
                    self.enhanced_waveform = enhanced;
                }
                Report::MicPlayed(g, recorded) if g == self.microphone_generation => {
                    self.played(recorded);
                }
                Report::MicPrepared(g, seq, recorded) if g == self.microphone_generation => {
                    self.prepared(seq, recorded);
                }
                Report::ShareSettings(g, settings) if g == self.state.generation => {
                    self.share_settings = settings;
                }
                Report::Shared(g, result) if g == self.state.generation => match result {
                    Ok(Some(has_audio)) if self.share.is_some() => {
                        let now = Instant::now();
                        let mut requested_audio = false;
                        if let Some(share) = &mut self.share {
                            requested_audio = share.audio;
                            share.audio = has_audio;
                            share.published = Some(now);
                        }
                        self.share_checked(now);
                        self.share_notice = if requested_audio && !has_audio {
                            Some(SHARE_WITHOUT_SOUND.into())
                        } else {
                            None
                        };
                    }
                    // Stopped while its picker was open: the stop covered it.
                    Ok(Some(_)) => self.send(Operation::StopShare),
                    Ok(None) => self.share = None,
                    Err(error) => {
                        self.share = None;
                        self.share_notice = Some(share_failure(&error));
                    }
                },
                Report::ShareEnded(g) if g == self.state.generation => {
                    self.share = None;
                }
                Report::ShareConfirmed(g, result) if g == self.state.generation => match result {
                    Ok(()) => self.share_checked(Instant::now()),
                    // The share already ended on the server.
                    Err(VoiceError::Media(error))
                        if error.code.as_deref() == Some("not_sharing") =>
                    {
                        self.share = None;
                        self.share_notice = Some(SHARE_ENDED.into());
                    }
                    Err(error) => self.share_notice = Some(error.to_string()),
                },
                Report::SpeakerFailed(g) if g == self.speaker_generation => {
                    self.stop_speaker_test();
                    self.speaker_failed = true;
                }
                Report::Devices(request, result, input, output)
                    if request == self.device_request =>
                {
                    self.refreshing_devices = false;
                    self.default_input = input.filter(|name| !name.is_empty());
                    self.default_output = output.filter(|name| !name.is_empty());
                    match result {
                        Ok(devices) => {
                            self.inputs = devices
                                .inputs
                                .into_iter()
                                .map(|device| (device.id, device.name))
                                .collect();
                            self.outputs = devices
                                .outputs
                                .into_iter()
                                .map(|device| (device.id, device.name))
                                .collect();
                            self.inputs_changed(Instant::now());
                        }
                        Err(error) => self.device_error = Some(error),
                    }
                }
                _ => {}
            }
        }
        let now = Instant::now();
        self.tick_share(now);
        self.send_due_prepare(now);
        if let Some(release) = self.next_speaking_release(now) {
            self.repaint.request_repaint_after(release);
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.leave();
        self.stop_speaker_test();
    }
}

pub enum VoiceOperation {
    Mute(bool),
    Deafen(bool),
    Input(String),
    Output(String),
    DefaultInput,
    DefaultOutput,
}

/// Why a share was refused, worded for whoever pressed Share.
fn share_failure(error: &VoiceError) -> String {
    match error {
        VoiceError::Media(error) => match (error.status, error.code.as_deref()) {
            (_, Some("already_sharing")) => "You\u{2019}re already sharing your screen.".into(),
            (_, Some("share_off")) => "Screen sharing is turned off.".into(),
            (Some(403), _) => "You don\u{2019}t have permission to share your screen here.".into(),
            // share_limit's message names the limit.
            _ => error.detail.clone(),
        },
        VoiceError::Local(detail) => detail.clone(),
    }
}

/// Why Join failed, worded for whoever pressed it. A missing or busy device
/// says what to change, since joining again alone fails the same way.
fn join_failure(detail: &str) -> String {
    let Some(device) = ["microphone", "speaker"]
        .into_iter()
        .find(|device| detail.ends_with(&format!("{device} is unavailable")))
    else {
        return match detail {
            "native audio devices are unavailable" => {
                "Couldn't join voice: this computer's audio devices are unavailable.".into()
            }
            _ => detail.into(),
        };
    };
    if detail.starts_with("selected ") {
        format!(
            "Couldn't join voice: your selected {device} is unavailable. \
             Choose another {device} or reconnect it, then join again."
        )
    } else if detail.starts_with("system default ") {
        format!(
            "Couldn't join voice: your system default {device} is unavailable. \
             Check your sound settings, then join again."
        )
    } else {
        format!(
            "Couldn't join voice: your {device} is unavailable. \
             Close other apps using it or reconnect it, then join again."
        )
    }
}

/// This computer's audio devices and the system default input and output
/// names. Tests never touch real audio hardware (as the device tests in
/// `media` are opt-in), so they get a fixed fixture instead.
type SystemDevices = (
    Result<media::AudioDevices, String>,
    Option<String>,
    Option<String>,
);

#[cfg(not(any(test, feature = "test-fixtures")))]
fn system_devices() -> SystemDevices {
    let devices = media::enumerate_audio_devices();
    // WASAPI's eConsole default matches our ADM selection. The ADM's
    // special name index instead returns the communications default.
    #[cfg(target_os = "windows")]
    let (input, output) = windows_default_names();
    // Our Linux ADM exposes the system-default route at index zero.
    #[cfg(not(target_os = "windows"))]
    let (input, output) = devices.as_ref().map_or((None, None), |devices| {
        (
            devices.inputs.first().map(|device| device.name.clone()),
            devices.outputs.first().map(|device| device.name.clone()),
        )
    });
    (devices, input, output)
}

#[cfg(any(test, feature = "test-fixtures"))]
fn system_devices() -> SystemDevices {
    let device = |id: &str, name: &str| media::AudioDevice {
        id: id.into(),
        name: name.into(),
    };
    (
        Ok(media::AudioDevices {
            inputs: vec![device("fixture-microphone", "Fixture microphone")],
            outputs: vec![device("fixture-headphones", "Fixture headphones")],
        }),
        Some("Fixture microphone".into()),
        Some("Fixture headphones".into()),
    )
}

/// The system default input's name, so a call can notice that device
/// leaving. As in `system_devices`, without querying the output endpoint.
#[cfg(all(target_os = "windows", not(test)))]
fn default_input_name(_inputs: &[(String, String)]) -> Option<String> {
    windows_default_names_for(false)
        .0
        .filter(|name| !name.is_empty())
}

#[cfg(not(all(target_os = "windows", not(test))))]
fn default_input_name(inputs: &[(String, String)]) -> Option<String> {
    inputs.first().map(|(_, name)| name.clone())
}

/// The WASAPI eConsole default input and output names, looked up on one
/// thread that lives as long as the app. cpal keeps one process-wide device
/// enumerator, created on whichever thread asks first, and that thread's COM
/// initialization must outlive it: a short-lived lookup thread tore COM down
/// when it ended, and the next lookup (Refresh) used the dangling enumerator
/// and crashed with STATUS_ACCESS_VIOLATION.
#[cfg(all(target_os = "windows", not(test)))]
pub fn windows_default_names() -> (Option<String>, Option<String>) {
    windows_default_names_for(true)
}

#[cfg(all(target_os = "windows", not(test)))]
fn windows_default_names_for(include_output: bool) -> (Option<String>, Option<String>) {
    use std::sync::OnceLock;
    type Lookup = (bool, Sender<(Option<String>, Option<String>)>);
    static LOOKUPS: OnceLock<Sender<Lookup>> = OnceLock::new();
    let lookups = LOOKUPS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Lookup>();
        // The sender is never dropped, so this thread (and COM on it) stays.
        let _ = std::thread::Builder::new()
            .name("caper-audio-endpoints".into())
            .spawn(move || {
                use rodio::cpal::traits::{DeviceTrait, HostTrait};
                let host = rodio::cpal::default_host();
                for (want_output, reply) in receiver {
                    let input = host
                        .default_input_device()
                        .and_then(|device| device.name().ok());
                    let output = want_output
                        .then(|| {
                            host.default_output_device()
                                .and_then(|device| device.name().ok())
                        })
                        .flatten();
                    let _ = reply.send((input, output));
                }
            });
        sender
    });
    let (reply, answer) = mpsc::channel();
    if lookups.send((include_output, reply)).is_err() {
        return (None, None);
    }
    answer
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or((None, None))
}

fn report(sender: &Sender<Report>, repaint: &Repaint, event: Report) {
    let _ = sender.send(event);
    repaint.request_repaint();
}

/// Web's connection diagnostics, limited to what native clients measure. Field names
/// match web's copied JSON.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionReport {
    #[serde(skip_serializing_if = "Option::is_none")]
    join: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transport_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ice_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    roster_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    checks: Option<String>,
    received_bytes: u64,
    sent_bytes: u64,
    receive_bitrate: f64,
    send_bitrate: f64,
    packets_lost: i64,
    max_jitter_ms: f64,
    round_trip_ms: f64,
    route: &'static str,
}

impl ConnectionReport {
    pub fn new(times: Option<&JoinTimes>, stats: &media::Diagnostics) -> Self {
        Self {
            join: times.map(|times| format!("Joined in {:.0} ms", times.joined_ms)),
            session_ms: times.map(|times| times.session_ms),
            transport_ms: times.map(|times| times.transport_ms),
            ice_ms: times.and_then(|times| times.ice_ms),
            roster_ms: times.map(|times| times.roster_ms),
            checks: stats.checks.clone(),
            received_bytes: stats.received_bytes,
            sent_bytes: stats.sent_bytes,
            receive_bitrate: stats.receive_bitrate,
            send_bitrate: stats.send_bitrate,
            packets_lost: stats.packets_lost,
            max_jitter_ms: stats.max_jitter_ms,
            round_trip_ms: stats.round_trip_ms,
            route: match stats.route {
                "relay" | "direct" => stats.route,
                _ => "unknown",
            },
        }
    }

    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let mut rows = Vec::new();
        if let (Some(join), Some(session), Some(transport), Some(roster)) = (
            &self.join,
            self.session_ms,
            self.transport_ms,
            self.roster_ms,
        ) {
            rows.push(("Joined", join.clone()));
            rows.push(("Session + publish", format!("{session:.0} ms")));
            rows.push((
                "Transport + state",
                match self.ice_ms {
                    Some(ice) => format!("{transport:.0} ms (ICE {ice:.0} ms)"),
                    None => format!("{transport:.0} ms"),
                },
            ));
            rows.push((
                "Connectivity checks",
                self.checks
                    .clone()
                    .unwrap_or_else(|| "Not observed yet".into()),
            ));
            rows.push(("Roster", format!("{roster:.0} ms")));
        }
        rows.extend([
            (
                "Received",
                format!("{:.2} MB", self.received_bytes as f64 / 1e6),
            ),
            (
                "Live receive",
                format!("{:.0} kbps", self.receive_bitrate / 1_000.0),
            ),
            ("Sent", format!("{:.2} MB", self.sent_bytes as f64 / 1e6)),
            (
                "Live send",
                format!("{:.0} kbps", self.send_bitrate / 1_000.0),
            ),
            ("Packets lost", self.packets_lost.to_string()),
            ("Max jitter", format!("{:.0} ms", self.max_jitter_ms)),
            ("RTT", format!("{:.0} ms", self.round_trip_ms)),
            (
                "Route",
                match self.route {
                    "relay" => "TURN relay",
                    "direct" => "Direct",
                    _ => "Not observed yet",
                }
                .into(),
            ),
        ]);
        rows
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn room_names_read_as_one_line() {
        for (names, expected) in [
            (&[][..], ""),
            (&["Maya"][..], "Maya"),
            (&["Maya", "Alex"][..], "Maya and Alex"),
            (&["Maya", "Alex", "Sam"][..], "Maya, Alex and Sam"),
            (&["Maya", "Alex", "Sam", "Ana"][..], "Maya, Alex and 2 more"),
            (
                &["Maya", "Alex", "Sam", "Ana", "Lee"][..],
                "Maya, Alex and 3 more",
            ),
        ] {
            assert_eq!(super::room_names(names), expected);
        }
    }

    #[test]
    fn a_room_you_are_in_elsewhere_says_so_instead_of_names() {
        let people: Vec<crate::model::VoiceOccupant> = serde_json::from_value(serde_json::json!([
            {"id": "a", "name": "Maya", "muted": false, "deafened": false},
            {"id": "b", "name": "Grok", "muted": false, "deafened": false, "own": true}
        ]))
        .unwrap();
        assert!(!people[0].own, "absent reads as false");
        assert_eq!(super::room_line(&people, false), super::ON_ANOTHER_DEVICE);
        assert_eq!(
            super::room_line(&people, true),
            "Maya and Grok",
            "joining from here lists the room"
        );
        assert_eq!(super::room_line(&people[..1], false), "Maya");
    }

    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn context(id: &str) -> CallContext {
        CallContext {
            channel_id: id.into(),
            channel_name: id.into(),
            space_name: "General".into(),
        }
    }

    #[test]
    fn join_failures_say_which_device_to_fix() {
        assert_eq!(
            join_failure("selected microphone is unavailable"),
            "Couldn't join voice: your selected microphone is unavailable. \
             Choose another microphone or reconnect it, then join again."
        );
        assert!(
            join_failure("system default speaker is unavailable")
                .starts_with("Couldn't join voice: your system default speaker")
        );
        assert!(join_failure("microphone is unavailable").contains("Close other apps"));
        assert_eq!(
            join_failure("Couldn\u{2019}t connect to the call. Try again."),
            "Couldn\u{2019}t connect to the call. Try again."
        );
    }

    #[test]
    fn preferences_preserve_asymmetric_device_ids_and_clamp_gain() {
        let preferences =
            Preferences::restore(r#"{"input":"mic-a","output":"speaker-b","master_percent":175}"#);
        assert_eq!(preferences.input.as_deref(), Some("mic-a"));
        assert_eq!(preferences.output.as_deref(), Some("speaker-b"));
        assert_eq!(preferences.master_percent, 175);
        assert_eq!(preferences.input_percent, 100);
        assert_eq!(preferences.processing_strength, 25);
        let live = Preferences::restore(r#"{"input_percent":163,"processing_strength":71}"#);
        assert_eq!(live.input_percent, 163);
        assert_eq!(live.processing_strength, 71);
        assert_eq!(
            Preferences::restore(&serde_json::to_string(&live).unwrap()),
            live
        );
        let clamped = Preferences::restore(r#"{"input_percent":201,"processing_strength":101}"#);
        assert_eq!(clamped.input_percent, 200);
        assert_eq!(clamped.processing_strength, 100);
        let zero = Preferences::restore(r#"{"input_percent":0,"processing_strength":0}"#);
        assert_eq!(zero.input_percent, 0);
        assert_eq!(zero.processing_strength, 0);
        assert_eq!(
            Preferences::restore(&serde_json::to_string(&preferences).unwrap()),
            preferences
        );
        assert_eq!(
            Preferences::restore(r#"{"master_percent":0}"#).master_percent,
            0
        );
        assert_eq!(
            Preferences::restore(r#"{"master_percent":201}"#).master_percent,
            200
        );
        assert_eq!(Preferences::restore("broken"), Preferences::default());
    }

    #[test]
    fn device_rows_list_the_default_s_device_once_as_the_default_row() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let device = |id: &str, name: &str| (id.to_owned(), name.to_owned());
        let row = |id: Option<&str>, name: &str| (id.map(str::to_owned), Some(name.to_owned()));
        voice.inputs = vec![device("built-in", "Built-in"), device("usb", "HyperX")];
        voice.outputs = vec![device("hdmi", "Monitor")];
        voice.default_input = Some("HyperX".into());
        assert_eq!(
            voice.device_rows(true),
            [row(None, "HyperX"), row(Some("built-in"), "Built-in")]
        );
        // An unknown default hides nothing.
        assert_eq!(
            voice.device_rows(false),
            [(None, None), row(Some("hdmi"), "Monitor")]
        );
        assert_eq!(voice.chosen_device_row(true), Some(0));
        voice.preferences.input = Some("built-in".into());
        assert_eq!(voice.chosen_device_row(true), Some(1));
        // A pin to the default's device shows on the default's row.
        voice.preferences.input = Some("usb".into());
        assert_eq!(voice.chosen_device_row(true), Some(0));
        voice.preferences.input = Some("gone".into());
        assert_eq!(voice.chosen_device_row(true), None);
    }

    #[test]
    fn chimes_for_joins_and_leaves_but_not_cancels_reconnects_or_while_deafened() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let mut revision = 0;
        let mut roster = |voice: &mut Voice, ids: &[&str]| {
            revision += 1;
            let participants: Vec<_> = ids
                .iter()
                .map(|id| serde_json::json!({"id": id, "name": id, "muted": false, "deafened": false, "tracks": []}))
                .collect();
            let snapshot = serde_json::from_value::<Snapshot>(
                serde_json::json!({"revision": revision, "participants": participants}),
            )
            .unwrap();
            voice
                .events
                .send(Report::Roster(voice.state.generation, snapshot))
                .unwrap();
            voice.receive();
            voice.take_sound()
        };
        voice.state.join(context("general"));
        voice.receive();
        voice.leave();
        assert_eq!(voice.take_sound(), None, "a cancelled join is silent");

        let generation = voice.state.join(context("general"));
        assert_eq!(roster(&mut voice, &["me"]), None);
        voice
            .events
            .send(Report::Connected(generation, "me".into(), vec![], vec![]))
            .unwrap();
        voice.receive();
        assert_eq!(voice.take_sound(), Some(VoiceSound::Join));
        assert_eq!(
            roster(&mut voice, &["me", "ana"]),
            Some(VoiceSound::PeerJoin)
        );
        assert_eq!(roster(&mut voice, &["me", "ana"]), None);
        assert_eq!(roster(&mut voice, &["me"]), Some(VoiceSound::PeerLeave));
        voice.command(VoiceOperation::Mute(true));
        assert_eq!(voice.take_sound(), Some(VoiceSound::Mute));
        voice.command(VoiceOperation::Mute(false));
        assert_eq!(voice.take_sound(), Some(VoiceSound::Unmute));
        voice.command(VoiceOperation::Deafen(true));
        assert_eq!(voice.take_sound(), Some(VoiceSound::Deafen));
        assert_eq!(roster(&mut voice, &["me", "ana"]), None);
        voice.command(VoiceOperation::Deafen(false));
        assert_eq!(voice.take_sound(), Some(VoiceSound::Undeafen));
        assert!(voice.state.reconnecting(generation));
        voice.receive();
        assert!(voice.state.connected(generation));
        voice.receive();
        assert_eq!(voice.take_sound(), None, "a reconnect is silent");
        voice.leave();
        assert_eq!(voice.take_sound(), Some(VoiceSound::Leave));
    }

    #[test]
    fn a_dm_call_you_start_says_calling_then_no_answer_until_someone_joins() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let mut revision = 0;
        let mut roster = |voice: &mut Voice, ids: &[&str]| {
            revision += 1;
            let participants: Vec<_> = ids
                .iter()
                .map(|id| serde_json::json!({"id": id, "name": id, "muted": false, "deafened": false, "tracks": []}))
                .collect();
            let snapshot = serde_json::from_value::<Snapshot>(
                serde_json::json!({"revision": revision, "participants": participants}),
            )
            .unwrap();
            voice
                .events
                .send(Report::Roster(voice.state.generation, snapshot))
                .unwrap();
            voice.receive();
        };
        let connect = |voice: &mut Voice, generation| {
            voice.direct = true;
            voice
                .events
                .send(Report::Connected(generation, "me".into(), vec![], vec![]))
                .unwrap();
            voice.receive();
        };

        // You start it: alone in the call.
        let generation = voice.state.join(context("Maya"));
        connect(&mut voice, generation);
        assert_eq!(
            voice.ring_status(Instant::now()),
            None,
            "not before your roster"
        );
        roster(&mut voice, &["me"]);
        let now = Instant::now();
        assert_eq!(voice.ring_status(now), Some(CALLING));
        assert_eq!(voice.poll_ring_sound(now), None, "waits for join chime");
        let pulse = now + Duration::from_secs(2);
        assert_eq!(voice.poll_ring_sound(pulse), Some(VoiceSound::Ring));
        assert_eq!(voice.poll_ring_sound(pulse + Duration::from_secs(1)), None);
        assert!(voice.until_next_ring_sound(pulse).is_some());
        let over = now + crate::calls::RING_FOR + Duration::from_secs(1);
        assert_eq!(voice.ring_status(over), Some(NO_ANSWER));
        assert_eq!(voice.poll_ring_sound(over), Some(VoiceSound::NoAnswer));
        assert_eq!(voice.poll_ring_sound(over), None, "plays no-answer once");
        // Someone answers; their leaving later is not "No answer" again.
        roster(&mut voice, &["me", "maya"]);
        assert_eq!(voice.ring_status(over), None);
        assert_eq!(voice.poll_ring_sound(over), None);
        roster(&mut voice, &["me"]);
        assert_eq!(voice.ring_status(over), None);

        // Joining a call someone is already in rings nobody.
        voice.leave();
        let generation = voice.state.join(context("Maya"));
        connect(&mut voice, generation);
        roster(&mut voice, &["maya", "me"]);
        assert_eq!(voice.ring_status(Instant::now()), None);

        // A channel's voice never rings.
        voice.leave();
        let generation = voice.state.join(context("general"));
        voice
            .events
            .send(Report::Connected(generation, "me".into(), vec![], vec![]))
            .unwrap();
        voice.receive();
        roster(&mut voice, &["me"]);
        assert_eq!(voice.ring_status(Instant::now()), None);
    }

    #[test]
    fn screen_shares_follow_the_roster_and_an_unanswered_check_stops_yours() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let (sender, commands) = mpsc::channel();
        let generation = voice.state.join(context("general"));
        voice.commands = Some(sender);
        let settings = ShareSettings {
            max_shares: 1,
            max_height: 1080,
            max_frame_rate: 60,
            max_bitrate_kbps: 8_000,
            check_after_seconds: 0,
            answer_within_seconds: 0,
        };
        for report in [
            Report::Connected(generation, "me".into(), vec![], vec![]),
            Report::ShareSettings(generation, Some(settings)),
        ] {
            voice.events.send(report).unwrap();
        }
        let roster = |voice: &mut Voice, revision: u64, sharer: Option<&str>| {
            let participants: Vec<_> = ["me", "ana"]
                .iter()
                .map(|id| {
                    let mut tracks = vec![
                        serde_json::json!({"id": format!("{id}-mic"), "kind": "microphone"}),
                        // A kind this client doesn't know is listed, never pulled.
                        serde_json::json!({"id": format!("{id}-x"), "kind": "hologram"}),
                    ];
                    if sharer == Some(*id) {
                        tracks.push(serde_json::json!({"id": format!("{id}-screen"), "kind": "screen"}));
                    }
                    serde_json::json!({"id": id, "name": id, "muted": false, "deafened": false, "tracks": tracks})
                })
                .collect();
            let snapshot = serde_json::from_value::<Snapshot>(
                serde_json::json!({"revision": revision, "participants": participants}),
            )
            .unwrap();
            voice
                .events
                .send(Report::Roster(generation, snapshot))
                .unwrap();
            voice.receive();
        };
        roster(&mut voice, 1, Some("ana"));
        assert_eq!(voice.participants.len(), 2, "unknown kinds keep the roster");
        let sharers: Vec<_> = voice.sharers().iter().map(|p| p.id.clone()).collect();
        assert_eq!(sharers, ["ana"]);
        assert!(voice.can_share() && voice.shares_full());
        assert_eq!(voice.share_tooltip(), "Someone is already sharing");
        voice.share_screen(ShareSource::Screen(1), "Entire screen".into(), true);
        assert!(voice.share.is_none(), "a full call refuses before asking");
        voice.watch("me");
        voice.watch("ana");
        assert!(matches!(commands.try_recv(), Ok(Operation::Watch(id, true)) if id == "ana"));
        assert!(commands.try_recv().is_err(), "you never watch yourself");

        // Ana stops: watching her is forgotten, and sharing is free again.
        roster(&mut voice, 2, None);
        assert!(voice.watching.is_empty() && !voice.shares_full());
        voice.share_screen(ShareSource::Screen(1), "Entire screen".into(), true);
        assert!(matches!(
            commands.try_recv(),
            Ok(Operation::Share {
                source: ShareSource::Screen(1),
                audio: true,
            })
        ));
        voice
            .events
            .send(Report::Shared(generation, Ok(Some(false))))
            .unwrap();
        voice.receive();
        assert_eq!(voice.share_notice.as_deref(), Some(SHARE_WITHOUT_SOUND));
        assert!(
            voice
                .share
                .as_ref()
                .is_some_and(|s| s.check_deadline.is_some() && !s.audio),
            "\u{201c}Still sharing?\u{201d} shows once its period ends"
        );
        voice.receive();
        assert!(voice.share.is_none());
        assert_eq!(voice.share_notice.as_deref(), Some(SHARE_UNANSWERED));
        assert!(matches!(commands.try_recv(), Ok(Operation::StopShare)));

        // Sharing with sound live produces no without-sound notice. A long check
        // period keeps "Still sharing?" from ending this share mid-test.
        voice.share_settings = Some(ShareSettings {
            check_after_seconds: 3_600,
            ..settings
        });
        voice.share_screen(ShareSource::Screen(1), "Entire screen".into(), true);
        assert!(matches!(
            commands.try_recv(),
            Ok(Operation::Share {
                source: ShareSource::Screen(1),
                audio: true,
            })
        ));
        voice
            .events
            .send(Report::Shared(generation, Ok(Some(true))))
            .unwrap();
        voice.receive();
        assert_eq!(voice.share_notice, None);
        assert!(voice.share.as_ref().is_some_and(|s| s.audio));
        roster(&mut voice, 3, Some("me"));
        assert_eq!(
            voice
                .sharers()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["me"]
        );
        voice.stop_sharing();
        assert!(
            voice.sharers().is_empty(),
            "stopping a share clears you from sharers immediately without waiting for the roster"
        );
        assert!(matches!(commands.try_recv(), Ok(Operation::StopShare)));

        // A roster still listing your share after it stopped asks again and never revives the row.
        roster(&mut voice, 4, Some("me"));
        assert!(voice.sharers().is_empty());
        assert!(matches!(commands.try_recv(), Ok(Operation::StopShare)));
    }

    #[test]
    fn roster_reports_cannot_roll_back_and_leave_resets_revision() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let generation = voice.state.generation;
        let snapshot = |revision: Option<u64>, started: u64| {
            serde_json::from_value::<Snapshot>(serde_json::json!({
                "revision": revision, "sessionStartedAt": started,
                "participants": [{"id": "peer", "name": started.to_string(), "muted": false,
                    "deafened": false, "tracks": []}]
            }))
            .unwrap()
        };
        for (revision, started, expected) in [
            (Some(8_u64), 80_u64, 80_u64),
            (Some(7), 70, 80),
            (None, 60, 80),
            (Some(8), 81, 81),
            (Some(9), 90, 90),
        ] {
            let snapshot = snapshot(revision, started);
            let report = if started == 80 || started == 81 {
                Report::Gateway(
                    generation,
                    media_gateway::Event::Snapshot {
                        generation,
                        snapshot,
                    },
                )
            } else {
                Report::Roster(generation, snapshot)
            };
            voice.events.send(report).unwrap();
            voice.receive();
            assert_eq!(voice.session_started_at, Some(expected));
            assert_eq!(voice.participants[0].name, expected.to_string());
        }
        voice.leave();
        voice
            .events
            .send(Report::Roster(
                voice.state.generation,
                snapshot(Some(1), 10),
            ))
            .unwrap();
        voice.receive();
        assert_eq!(voice.session_started_at, Some(10));
    }

    #[test]
    fn participant_preferences_survive_roster_changes_but_not_call_replacement() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let snapshot: Snapshot = serde_json::from_str(r#"{"participants":[
            {"id":"self","name":"Me","muted":false,"deafened":false,"tracks":[{"id":"own","kind":"microphone"}]},
            {"id":"a","name":"A","muted":false,"deafened":false,"tracks":[{"id":"track-a","kind":"microphone"}]},
            {"id":"b","name":"B","muted":false,"deafened":false,"tracks":[{"id":"track-b","kind":"microphone"}]}
        ]}"#).unwrap();
        voice.self_id = "self".into();
        voice.roster(snapshot.clone());
        voice.set_master_gain(75);
        voice.set_participant_playback(
            "a",
            TrackPlayback {
                gain_percent: 135,
                muted: true,
            },
        );
        voice.set_participant_playback(
            "self",
            TrackPlayback {
                gain_percent: 0,
                muted: true,
            },
        );
        assert!(!voice.participant_playback.contains_key("self"));
        assert_eq!(voice.playback("a").gain_percent, 135);
        assert!(voice.playback("a").muted);
        assert_eq!(voice.playback("b").gain_percent, 100);
        assert!(!voice.playback("b").muted);
        let mut republished = snapshot;
        republished.participants[1].tracks[0].id = "replacement-a".into();
        voice.roster(republished);
        assert!(voice.playback("a").muted);
        assert_eq!(voice.playback("a").gain_percent, 135);
        let generation = voice.state.generation;
        voice.leave();
        voice
            .events
            .send(Report::Diagnostics(
                generation,
                media::Diagnostics {
                    received_bytes: 555,
                    ..Default::default()
                },
            ))
            .unwrap();
        voice.receive();
        assert!(voice.participant_playback.is_empty());
        assert!(
            voice.diagnostics.is_none(),
            "late statistics must not resurrect a ended call"
        );
        assert_eq!(voice.preferences.master_percent, 75);
    }

    const SAMPLE: Recorded = Recorded {
        seconds: 2.7,
        silent: false,
    };

    fn recording_voice() -> (Voice, Receiver<MicCommand>) {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let (sender, receiver) = mpsc::channel();
        voice.microphone_commands = Some(sender);
        voice.microphone_control = Some(MicTestControl::new());
        voice.microphone = MicrophoneState::Recording(Instant::now());
        (voice, receiver)
    }

    fn deliver(voice: &mut Voice, report: Report) {
        voice.events.send(report).unwrap();
        voice.receive();
    }

    #[test]
    fn comparison_plays_natural_then_enhanced_like_web() {
        let (mut voice, receiver) = recording_voice();
        let g = voice.microphone_generation;
        deliver(
            &mut voice,
            Report::Microphone(g, Ok(MicrophoneState::Ready(SAMPLE))),
        );
        assert!(matches!(
            receiver.try_recv(),
            Ok(MicCommand::Play(false, 100, _))
        ));
        deliver(&mut voice, Report::MicPlayed(g, SAMPLE));
        assert!(matches!(
            receiver.try_recv(),
            Ok(MicCommand::Play(true, _, _))
        ));
        assert_eq!(
            voice.microphone,
            MicrophoneState::Playing {
                recorded: SAMPLE,
                enhanced: true
            }
        );
        deliver(&mut voice, Report::MicPlayed(g, SAMPLE));
        assert_eq!(voice.microphone, MicrophoneState::Ready(SAMPLE));
        voice.play_mic_sample(false);
        receiver.try_recv().unwrap();
        deliver(&mut voice, Report::MicPlayed(g, SAMPLE));
        assert!(
            receiver.try_recv().is_err(),
            "enhanced follows only the first natural ending"
        );
    }

    #[test]
    fn stopping_natural_does_not_start_enhanced() {
        let (mut voice, receiver) = recording_voice();
        let g = voice.microphone_generation;
        deliver(
            &mut voice,
            Report::Microphone(g, Ok(MicrophoneState::Ready(SAMPLE))),
        );
        receiver.try_recv().unwrap();
        voice.stop_mic_playback();
        deliver(&mut voice, Report::MicPlayed(g, SAMPLE));
        assert!(receiver.try_recv().is_err());
        assert_eq!(voice.microphone, MicrophoneState::Ready(SAMPLE));
    }

    #[test]
    fn changed_enhancement_prepares_once_after_the_web_delay() {
        let (mut voice, receiver) = recording_voice();
        let g = voice.microphone_generation;
        deliver(
            &mut voice,
            Report::Microphone(g, Ok(MicrophoneState::Ready(SAMPLE))),
        );
        receiver.try_recv().unwrap();
        deliver(&mut voice, Report::MicPlayed(g, SAMPLE));
        receiver.try_recv().unwrap();
        voice.set_input_processing(100, 40);
        voice.set_input_processing(100, 60);
        voice.receive();
        assert!(receiver.try_recv().is_err(), "debounced like web");
        std::thread::sleep(PREPARE_DELAY);
        voice.receive();
        let Ok(MicCommand::Prepare(seq, 100, 60)) = receiver.try_recv() else {
            panic!("expected Prepare(seq, 100, 60)");
        };
        assert!(receiver.try_recv().is_err());
        assert_eq!(voice.microphone, MicrophoneState::Processing(SAMPLE));
        // The interrupted enhanced playback reports after Prepare was queued.
        deliver(&mut voice, Report::MicPlayed(g, SAMPLE));
        assert_eq!(voice.microphone, MicrophoneState::Processing(SAMPLE));
        let updated = Recorded {
            seconds: 2.7,
            silent: false,
        };
        deliver(&mut voice, Report::MicPrepared(g, seq, updated));
        assert!(
            matches!(receiver.try_recv(), Ok(MicCommand::Play(true, _, _))),
            "after natural has ended, a new enhanced sample plays"
        );
        assert!(receiver.try_recv().is_err());
        assert_eq!(
            voice.microphone,
            MicrophoneState::Playing {
                recorded: updated,
                enhanced: true
            }
        );
    }

    #[test]
    fn silent_recording_stays_ready_without_autoplaying() {
        let (mut voice, receiver) = recording_voice();
        let g = voice.microphone_generation;
        let silent = Recorded {
            seconds: 2.0,
            silent: true,
        };
        deliver(
            &mut voice,
            Report::Microphone(g, Ok(MicrophoneState::Ready(silent))),
        );
        assert!(
            receiver.try_recv().is_err(),
            "silent recordings must not auto-play"
        );
        assert_eq!(voice.microphone, MicrophoneState::Ready(silent));
        voice.play_mic_sample_from(false, 0.25);
        assert!(
            receiver.try_recv().is_err(),
            "manual playback on a silent recording is refused"
        );
    }

    #[test]
    fn finish_mic_recording_transitions_immediately_and_still_autoplays_when_ready() {
        let (mut voice, receiver) = recording_voice();
        let g = voice.microphone_generation;
        voice.finish_mic_recording();
        assert_eq!(voice.microphone, MicrophoneState::Finishing);
        deliver(
            &mut voice,
            Report::Microphone(g, Ok(MicrophoneState::Ready(SAMPLE))),
        );
        assert!(matches!(
            receiver.try_recv(),
            Ok(MicCommand::Play(false, 100, _))
        ));
        assert_eq!(
            voice.microphone,
            MicrophoneState::Playing {
                recorded: SAMPLE,
                enhanced: false
            }
        );
    }

    #[test]
    fn stale_prepare_seq_is_ignored_until_latest_completes() {
        let (mut voice, receiver) = recording_voice();
        let g = voice.microphone_generation;
        deliver(
            &mut voice,
            Report::Microphone(g, Ok(MicrophoneState::Ready(SAMPLE))),
        );
        receiver.try_recv().unwrap();
        deliver(&mut voice, Report::MicPlayed(g, SAMPLE));
        receiver.try_recv().unwrap();
        voice.set_input_processing(100, 40);
        std::thread::sleep(PREPARE_DELAY);
        voice.receive();
        let Ok(MicCommand::Prepare(seq1, 100, 40)) = receiver.try_recv() else {
            panic!("first prepare");
        };
        voice.set_input_processing(100, 80);
        std::thread::sleep(PREPARE_DELAY);
        voice.receive();
        let Ok(MicCommand::Prepare(seq2, 100, 80)) = receiver.try_recv() else {
            panic!("second prepare");
        };
        assert_ne!(seq1, seq2);
        // Stale completion must not exit Processing prematurely.
        deliver(&mut voice, Report::MicPrepared(g, seq1, SAMPLE));
        assert_eq!(voice.microphone, MicrophoneState::Processing(SAMPLE));
        deliver(&mut voice, Report::MicPrepared(g, seq2, SAMPLE));
        assert!(matches!(
            voice.microphone,
            MicrophoneState::Playing { enhanced: true, .. }
        ));
    }

    #[test]
    fn input_meter_scales_like_web_and_rests_flat() {
        let (mut voice, _receiver) = recording_voice();
        let now = Instant::now();
        voice.sample_input_meter(now);
        assert_eq!(voice.input_meter.len(), INPUT_METER_BARS);
        assert!(voice.input_meter.iter().all(|level| *level == 0.0));
        voice.microphone = MicrophoneState::Idle;
        voice.input_meter[0] = 0.5;
        voice.sample_input_meter(now);
        assert!(voice.input_meter.iter().all(|level| *level == 0.0));
    }

    #[test]
    fn speaker_volume_and_stop_reach_the_running_test() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let control = SpeakerTestControl::new(100);
        voice.speaker_control = Some(control.clone());
        voice.speaker_testing = true;
        voice.set_master_gain(150);
        voice.stop_speaker_test();
        assert!(control.is_stopped());
        assert!(!voice.speaker_testing);
        let generation = voice.speaker_generation.wrapping_sub(1);
        deliver(&mut voice, Report::SpeakerFailed(generation));
        assert!(
            !voice.speaker_failed,
            "a stopped test cannot report failure"
        );
        let current = voice.speaker_generation;
        deliver(&mut voice, Report::SpeakerFailed(current));
        assert!(voice.speaker_failed);
    }

    #[test]
    fn mic_sample_commands_use_current_gain_and_discard_rejects_late_completion() {
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let (sender, receiver) = mpsc::channel();
        voice.microphone_commands = Some(sender);
        voice.microphone_control = Some(MicTestControl::new());
        voice.microphone = MicrophoneState::Ready(SAMPLE);
        voice.set_master_gain(143);
        voice.play_mic_sample(true);
        let Ok(MicCommand::Play(enhanced, volume, _)) = receiver.try_recv() else {
            panic!("play command");
        };
        assert!(enhanced);
        assert_eq!(volume, 143);
        voice.stop_mic_playback();
        voice.play_mic_sample(false);
        assert!(
            receiver.try_recv().is_err(),
            "do not queue overlapping playback"
        );
        let generation = voice.microphone_generation;
        voice.stop_mic_test();
        voice
            .events
            .send(Report::Microphone(
                generation,
                Ok(MicrophoneState::Ready(SAMPLE)),
            ))
            .unwrap();
        voice
            .events
            .send(Report::Microphone(generation, Err("old error".into())))
            .unwrap();
        voice.receive();
        assert!(matches!(voice.microphone, MicrophoneState::Idle));
        assert!(voice.microphone_error.is_none());
        assert!(voice.microphone_commands.is_none());
    }

    #[test]
    fn speaking_follows_web_release_and_never_lights_muted_voices() {
        let loud = Instant::now();
        assert!(!speaking_at(None, false, loud));
        assert!(speaking_at(Some(loud), false, loud));
        assert!(speaking_at(
            Some(loud),
            false,
            loud + Duration::from_millis(179)
        ));
        assert!(!speaking_at(
            Some(loud),
            false,
            loud + Duration::from_millis(180)
        ));
        assert!(!speaking_at(Some(loud), true, loud), "muted is never lit");

        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        voice.self_id = "self".into();
        voice.activity = VoiceActivity {
            local: Some(loud),
            participants: [("a".to_owned(), loud - Duration::from_millis(100))].into(),
        };
        assert!(voice.speaking("self", false, loud));
        assert!(!voice.speaking("self", true, loud), "local mute wins");
        assert!(voice.speaking("a", false, loud));
        assert!(!voice.speaking("a", true, loud), "their muted flag wins");
        assert!(!voice.speaking("b", false, loud));
        assert_eq!(
            voice.next_speaking_release(loud),
            Some(Duration::from_millis(80))
        );
        assert_eq!(
            voice.next_speaking_release(loud + Duration::from_millis(180)),
            None
        );
        let generation = voice.state.generation;
        voice.leave();
        voice
            .events
            .send(Report::Activity(
                generation,
                VoiceActivity {
                    local: Some(loud),
                    participants: BTreeMap::new(),
                },
                (true, BTreeSet::new()),
            ))
            .unwrap();
        voice.receive();
        assert_eq!(voice.activity, VoiceActivity::default());
    }

    thread_local! {
        /// How often the fake hardware was asked for an input, and its answer.
        static REPLACED: std::cell::Cell<(usize, bool)> = const { std::cell::Cell::new((0, true)) };
    }

    fn fake_input(_: &JoinControl, _: Option<&str>) -> Result<(), String> {
        let (asked, works) = REPLACED.get();
        REPLACED.set((asked + 1, works));
        works
            .then_some(())
            .ok_or_else(|| "system default microphone is unavailable".into())
    }

    /// An unmuted call whose hardware is `fake_input`, and what it tells
    /// the room.
    fn call_with_fake_input(works: bool) -> (Voice, Receiver<Operation>) {
        REPLACED.set((0, works));
        let mut voice = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        let (sender, room) = mpsc::channel();
        voice.control = Some(JoinControl::new());
        voice.commands = Some(sender);
        voice.replace_input = fake_input;
        (voice, room)
    }

    #[test]
    fn a_lost_input_reopens_the_default_once_then_mutes_like_a_mute() {
        let start = Instant::now();
        let (mut voice, room) = call_with_fake_input(true);
        voice.preferences.input = Some("usb-microphone".into());

        voice.input_lost(start);
        assert_eq!(REPLACED.get().0, 1, "the system default is opened");
        assert!(
            voice.preferences.input.is_none(),
            "the lost choice is forgotten"
        );
        assert!(!voice.state.audio.muted && !voice.microphone_lost);
        assert!(room.try_recv().is_err(), "the call keeps publishing");

        // The replacement goes inside the window: no second reopen.
        voice.input_lost(start + Duration::from_millis(9_999));
        assert_eq!(REPLACED.get().0, 1, "one reopen only");
        assert!(voice.state.audio.muted && voice.microphone_lost);
        assert!(voice.control.is_some(), "the call stays connected");
        assert_eq!(voice.error.as_deref(), Some(MICROPHONE_DISCONNECTED_DETAIL));
        assert!(
            matches!(room.try_recv(), Ok(Operation::Mute(true))),
            "the room is told as for a mute the user pressed"
        );
        // Muted already: a late report changes nothing.
        voice.input_lost(start + Duration::from_secs(60));
        assert_eq!(REPLACED.get().0, 1);
        assert!(room.try_recv().is_err());
    }

    #[test]
    fn a_replacement_that_lasts_ten_seconds_may_be_replaced_again() {
        let start = Instant::now();
        assert!(may_reopen_input(None, start));
        assert!(!may_reopen_input(Some(start), start));
        assert!(!may_reopen_input(
            Some(start),
            start + Duration::from_millis(9_999)
        ));
        assert!(may_reopen_input(
            Some(start),
            start + Duration::from_secs(10)
        ));

        let (mut voice, room) = call_with_fake_input(true);
        voice.input_lost(start);
        voice.input_lost(start + Duration::from_secs(10));
        assert_eq!(REPLACED.get().0, 2);
        assert!(!voice.state.audio.muted && !voice.microphone_lost);
        assert!(room.try_recv().is_err());
    }

    #[test]
    fn a_default_that_cannot_open_mutes_at_once() {
        let (mut voice, room) = call_with_fake_input(false);
        voice.input_lost(Instant::now());
        assert_eq!(REPLACED.get().0, 1);
        assert!(voice.state.audio.muted && voice.microphone_lost);
        assert!(matches!(room.try_recv(), Ok(Operation::Mute(true))));
    }

    #[test]
    fn unmuting_a_lost_microphone_opens_an_input_first() {
        let start = Instant::now();
        let (mut voice, room) = call_with_fake_input(false);
        voice.input_lost(start);
        assert!(matches!(room.try_recv(), Ok(Operation::Mute(true))));
        voice.error = None;

        // No input: the unmute does not happen and says why.
        voice.command(VoiceOperation::Mute(false));
        assert_eq!(REPLACED.get().0, 2, "an input is asked for");
        assert!(voice.state.audio.muted && voice.microphone_lost);
        assert_eq!(voice.error.as_deref(), Some(MICROPHONE_DISCONNECTED_DETAIL));
        assert!(room.try_recv().is_err(), "the room never hears an unmute");

        // An input: it is opened, and only then is the call unmuted.
        REPLACED.set((0, true));
        voice.command(VoiceOperation::Mute(false));
        assert_eq!(REPLACED.get().0, 1);
        assert!(!voice.state.audio.muted && !voice.microphone_lost);
        assert!(voice.error.is_none(), "its message goes with the loss");
        assert!(matches!(room.try_recv(), Ok(Operation::Mute(false))));

        // That input failing as it starts mutes again without another try.
        voice.input_lost(Instant::now());
        assert_eq!(REPLACED.get().0, 1);
        assert!(voice.state.audio.muted && voice.microphone_lost);
        assert!(matches!(room.try_recv(), Ok(Operation::Mute(true))));

        // Choosing an input that opens makes the next unmute an ordinary one.
        voice.command(VoiceOperation::Input("other-microphone".into()));
        assert_eq!(REPLACED.get().0, 2, "chosen with nothing to fall back to");
        assert!(!voice.microphone_lost && voice.state.audio.muted);
        voice.command(VoiceOperation::Mute(false));
        assert_eq!(REPLACED.get().0, 2);
        assert!(!voice.state.audio.muted);
    }

    #[test]
    fn the_device_list_forgets_a_missing_input_and_recovers_the_call() {
        let listed = |names: &[&str]| -> Vec<(String, String)> {
            names
                .iter()
                .map(|name| ((*name).to_owned(), (*name).to_owned()))
                .collect()
        };
        assert!(input_gone(
            Some("usb"),
            Some("built-in"),
            &listed(&["built-in"])
        ));
        assert!(!input_gone(Some("usb"), Some("gone"), &listed(&["usb"])));
        assert!(input_gone(None, Some("usb"), &listed(&["built-in"])));
        assert!(!input_gone(
            None,
            Some("usb"),
            &listed(&["built-in", "usb"])
        ));
        assert!(!input_gone(None, None, &[]));

        // Outside a call (Audio settings' refresh): the fixture list has no
        // "usb", so the remembered choice is forgotten; a listed one stays.
        let mut idle = Voice::new(
            Url::parse("http://127.0.0.1:9/").unwrap(),
            Repaint::new(|_| ()),
        );
        for (remembered, kept) in [("usb", false), ("fixture-microphone", true)] {
            idle.preferences.input = Some(remembered.into());
            idle.device_request += 1;
            let (devices, input, output) = system_devices();
            idle.events
                .send(Report::Devices(idle.device_request, devices, input, output))
                .unwrap();
            idle.receive();
            assert_eq!(idle.preferences.input.is_some(), kept, "{remembered}");
        }

        // In a call: the chosen input leaves the list.
        let (mut voice, room) = call_with_fake_input(true);
        let generation = voice.state.generation;
        let inputs = |voice: &mut Voice, names: &[&str], default: Option<&str>| {
            voice
                .events
                .send(Report::Inputs(
                    generation,
                    listed(names),
                    default.map(str::to_owned),
                ))
                .unwrap();
            voice.receive();
        };
        voice.preferences.input = Some("usb".into());
        inputs(&mut voice, &["built-in", "usb"], Some("built-in"));
        assert_eq!(REPLACED.get().0, 0);
        inputs(&mut voice, &["built-in"], Some("built-in"));
        assert_eq!(REPLACED.get().0, 1, "the default replaces it");
        assert!(voice.preferences.input.is_none() && !voice.state.audio.muted);

        // On the system default (now "built-in"): the default moving to a
        // new device, or its name being unreadable, loses nothing while the
        // captured device is still listed. That device leaving does, and
        // inside the window it mutes.
        inputs(&mut voice, &["built-in", "headset"], Some("headset"));
        inputs(&mut voice, &["built-in"], None);
        assert_eq!(REPLACED.get().0, 1);
        assert!(!voice.state.audio.muted);
        inputs(&mut voice, &["headset"], Some("headset"));
        assert_eq!(REPLACED.get().0, 1, "one reopen only");
        assert!(voice.state.audio.muted && voice.microphone_lost);
        assert!(matches!(room.try_recv(), Ok(Operation::Mute(true))));

        // Muted: a missing choice is still forgotten, and capture is told.
        voice.command(VoiceOperation::Input("usb".into()));
        assert_eq!(REPLACED.get().0, 2);
        inputs(&mut voice, &["headset", "usb"], Some("headset"));
        assert_eq!(voice.preferences.input.as_deref(), Some("usb"));
        inputs(&mut voice, &["headset"], Some("headset"));
        assert!(voice.preferences.input.is_none());
        assert_eq!(REPLACED.get().0, 3);
        assert!(room.try_recv().is_err());

        // Unmuted on the default again ("headset"), outside the window: its
        // leaving is replaced once more.
        voice.command(VoiceOperation::Mute(false));
        assert!(matches!(room.try_recv(), Ok(Operation::Mute(false))));
        voice.input_reopened = None;
        inputs(&mut voice, &["built-in"], Some("built-in"));
        assert_eq!(REPLACED.get().0, 4);
        assert!(!voice.state.audio.muted && !voice.microphone_lost);
    }

    #[test]
    fn prejoin_controls_change_intent_without_starting_a_call() {
        let mut voice = Voice::new(
            Url::parse("https://caper.chat/").unwrap(),
            Repaint::new(|_| ()),
        );
        voice.command(VoiceOperation::Mute(true));
        voice.command(VoiceOperation::Deafen(true));
        voice.command(VoiceOperation::Deafen(false));
        assert!(voice.state.audio.muted);
        assert!(!voice.state.audio.deafened);
        voice.command(VoiceOperation::Mute(true));
        voice.command(VoiceOperation::Deafen(false));
        assert!(
            voice.state.audio.muted,
            "an idempotent undeafen preserves mute"
        );
        voice.command(VoiceOperation::Deafen(true));
        voice.command(VoiceOperation::Mute(false));
        assert!(!voice.state.audio.muted);
        assert!(!voice.state.audio.deafened);
        voice.command(VoiceOperation::Input("mic-b".into()));
        voice.command(VoiceOperation::Output("speaker-c".into()));
        voice.command(VoiceOperation::DefaultInput);
        assert!(voice.preferences.input.is_none());
        assert_eq!(voice.preferences.output.as_deref(), Some("speaker-c"));
        voice.command(VoiceOperation::DefaultOutput);
        assert!(voice.preferences.output.is_none());
        voice.set_input_processing(157, 63);
        assert_eq!(voice.preferences.input_percent, 157);
        assert_eq!(voice.preferences.processing_strength, 63);
        assert_eq!(voice.state.phase, Phase::Idle);
        assert!(voice.control.is_none());
        assert!(voice.commands.is_none());
    }

    #[test]
    fn actual_join_denial_fails_closed_and_browsing_never_cancels_the_other_call() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", server.local_addr().unwrap())).unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut bytes = [0; 4096];
            let count = stream.read(&mut bytes).unwrap();
            assert!(String::from_utf8_lossy(&bytes[..count]).starts_with("POST /api/media/join "));
            assert!(
                !String::from_utf8_lossy(&bytes[..count])
                    .to_ascii_lowercase()
                    .contains("authorization:")
            );
            stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: 50\r\nConnection: close\r\n\r\n{\"code\":\"access_denied\",\"error\":\"No voice access\"}").unwrap();
        });
        let mut voice = Voice::new(base, Repaint::new(|_| ()));
        voice.join(
            context("general"),
            None,
            Some("account-not-for-public-media".into()),
            "Guest".into(),
            12_345,
            None,
        );
        voice.state.browse("planning".into());
        assert_eq!(voice.state.active_channel(), Some("general"));
        assert_eq!(voice.session_started_at, Some(12_345));
        handle.join().unwrap();
        for _ in 0..100 {
            voice.receive();
            if voice.error.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(voice.state.phase, Phase::Idle);
        assert_eq!(voice.error.as_deref(), Some("No voice access"));
    }

    #[test]
    fn leave_during_real_join_request_cancels_and_rejects_late_completion() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}/", server.local_addr().unwrap())).unwrap();
        let (started, received) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut bytes = [0; 4096];
            let count = stream.read(&mut bytes).unwrap();
            assert!(String::from_utf8_lossy(&bytes[..count]).starts_with("POST /api/media/join "));
            started.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(200));
        });
        let mut voice = Voice::new(base, Repaint::new(|_| ()));
        voice.join(
            context("general"),
            None,
            None,
            "Guest".into(),
            12_345,
            Some(10_000),
        );
        assert_eq!(voice.session_started_at, Some(10_000));
        received.recv_timeout(Duration::from_secs(3)).unwrap();
        let now = Instant::now();
        voice.leave();
        assert!(now.elapsed() < Duration::from_millis(100));
        handle.join().unwrap();
        voice.receive();
        assert_eq!(voice.state.phase, Phase::Idle);
        assert!(voice.error.is_none());
    }
}
