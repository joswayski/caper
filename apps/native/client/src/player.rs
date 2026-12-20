//! In-app video and voice playback. The bundled FFmpeg (Windows: caper-media)
//! decodes in two processes: video
//! as raw BGRA frames at a constant rate, audio as 48 kHz stereo float PCM.
//! Audio plays through rodio and is the clock; frames show when the clock
//! reaches them. Without audio, a wall clock stands in. Seeking restarts both
//! decoders at the new time.

use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::{OutputStreamBuilder, Sink, Source};

/// The largest even size within `fit` (and the video's own size) that keeps
/// the aspect ratio.
pub fn output_size(width: u32, height: u32, fit: [f32; 2]) -> [usize; 2] {
    let (width, height) = (width.max(2) as f32, height.max(2) as f32);
    let scale = (fit[0] / width).min(fit[1] / height).clamp(0.01, 1.0);
    let even = |value: f32| ((value * scale / 2.0).round() as usize * 2).max(2);
    [even(width), even(height)]
}

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
/// Samples per audio chunk sent from the decoder (about 43 ms of stereo).
const CHUNK_SAMPLES: usize = 4096;
/// About 1.4 s of audio and three frames are buffered ahead.
const AUDIO_CHUNKS: usize = 32;
const VIDEO_FRAMES: usize = 3;
/// Samples accumulated locally before updating the shared playback clock.
const PLAYED_BATCH: u64 = 256;
const DEFAULT_FPS: f32 = 30.0;
const MAX_FPS: f32 = 60.0;

/// Voice playback speeds offered across desktop clients, matching web/mobile.
pub const PLAYBACK_SPEEDS: [f32; 5] = [0.5, 0.75, 1.0, 1.5, 2.0];

pub fn normalize_speed(speed: f32) -> f32 {
    PLAYBACK_SPEEDS
        .iter()
        .copied()
        .find(|&s| (s - speed).abs() < 0.01)
        .unwrap_or(1.0)
}

pub fn speed_label(speed: f32) -> &'static str {
    if (speed - 0.5).abs() < 0.01 {
        "0.5×"
    } else if (speed - 0.75).abs() < 0.01 {
        "0.75×"
    } else if (speed - 1.5).abs() < 0.01 {
        "1.5×"
    } else if (speed - 2.0).abs() < 0.01 {
        "2×"
    } else {
        "1×"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Loading,
    Playing,
    Paused,
    Ended,
}

/// What the decoders need: an FFmpeg input (a file path or a loopback URL)
/// and the display size to scale to.
pub struct Player {
    binary: std::path::PathBuf,
    input: String,
    /// Output frame size (even, at most the video's own size).
    size: [usize; 2],
    duration_ms: Option<u64>,
    fps: f32,
    state: State,
    /// Where playback starts or stays while paused.
    position_ms: u64,
    volume: f32,
    speed: f32,
    muted: bool,
    looping: bool,
    session: Option<Session>,
    error: Option<String>,
    audio_only: bool,
}

/// Owns a decoded BGRA video frame buffer and returns it to the decoder's
/// recycle channel when dropped (e.g. when `glib::Bytes::from_owned` releases
/// the previous texture), eliminating per-frame heap allocations during playback.
pub struct RecycledFrame {
    pixels: Option<Vec<u8>>,
    recycle: Option<SyncSender<Vec<u8>>>,
}

impl AsRef<[u8]> for RecycledFrame {
    fn as_ref(&self) -> &[u8] {
        self.pixels.as_deref().unwrap_or(&[])
    }
}

impl Drop for RecycledFrame {
    fn drop(&mut self) {
        if let Some(pixels) = self.pixels.take()
            && let Some(recycle) = &self.recycle
        {
            let _ = recycle.try_send(pixels);
        }
    }
}

struct Frame {
    pts_ms: u64,
    pixels: Vec<u8>,
}

struct Session {
    start_ms: u64,
    frames: Receiver<Frame>,
    recycle: SyncSender<Vec<u8>>,
    next: Option<Frame>,
    video_done: bool,
    video: Arc<Mutex<Option<Child>>>,
    audio: Option<Audio>,
    /// Wall-clock fallback: when it (re)started and from which time.
    wall: Option<(Instant, u64)>,
    shown_any: bool,
}

fn reap_child(mut child: Child) {
    let _ = child.kill();
    let _ = std::thread::Builder::new()
        .name("caper-ffmpeg-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(child) = self
            .video
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            reap_child(child);
        }
    }
}

impl Player {
    /// `width`/`height` are the video's display size (rotation applied);
    /// `fit` bounds the decoded frames, which are never enlarged.
    pub fn new(
        binary: &std::path::Path,
        input: String,
        width: u32,
        height: u32,
        duration_ms: Option<u64>,
        fps: Option<f32>,
        fit: [f32; 2],
    ) -> Self {
        Self {
            binary: binary.to_owned(),
            input,
            size: output_size(width, height, fit),
            duration_ms,
            fps: fps
                .filter(|fps| fps.is_finite() && *fps > 0.0)
                .map_or(DEFAULT_FPS, |fps| fps.min(MAX_FPS)),
            state: State::Loading,
            position_ms: 0,
            volume: 1.0,
            speed: 1.0,
            muted: false,
            looping: false,
            session: None,
            error: None,
            audio_only: false,
        }
    }

    /// Sound alone (a voice message): no picture decoder runs, and the
    /// audio clock ends playback.
    pub fn audio(binary: &std::path::Path, input: String, duration_ms: Option<u64>) -> Self {
        Self {
            audio_only: true,
            ..Self::new(binary, input, 2, 2, duration_ms, None, [2.0, 2.0])
        }
    }

    /// Enables seamless muted looping (for GIF-style animated videos): uses
    /// FFmpeg `-stream_loop -1` and skips the audio decoder and rodio output.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
        if looping {
            self.muted = true;
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.duration_ms
    }

    /// The decoded frame size, for laying out before the first frame.
    pub fn frame_size(&self) -> [usize; 2] {
        self.size
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.apply_volume();
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.apply_volume();
    }

    fn apply_volume(&self) {
        if let Some(audio) = self
            .session
            .as_ref()
            .and_then(|session| session.audio.as_ref())
        {
            audio.command(AudioCommand::Volume(if self.muted {
                0.0
            } else {
                self.volume
            }));
        }
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn set_speed(&mut self, speed: f32) {
        let clamped = speed.clamp(0.5, 2.5);
        self.speed = clamped;
        if let Some(audio) = self
            .session
            .as_ref()
            .and_then(|session| session.audio.as_ref())
        {
            audio.command(AudioCommand::Speed(clamped));
        }
    }

    /// Current playback time.
    pub fn position_ms(&self) -> u64 {
        let pos = match (&self.session, self.state) {
            (Some(session), State::Playing) => session.clock_ms(),
            _ => self.position_ms,
        };
        if self.looping {
            self.duration_ms.filter(|&d| d > 0).map_or(pos, |d| pos % d)
        } else {
            pos.min(self.duration_ms.unwrap_or(u64::MAX))
        }
    }

    pub fn play(&mut self) {
        match self.state {
            State::Playing => {}
            State::Ended => self.seek(0, true),
            State::Loading | State::Paused => match &mut self.session {
                Some(session) => {
                    session.resume(self.position_ms);
                    self.state = State::Playing;
                }
                None => self.start(self.position_ms, true),
            },
        }
    }

    pub fn pause(&mut self) {
        if self.state == State::Playing {
            self.position_ms = self.position_ms();
            if let Some(session) = &mut self.session {
                session.pause();
            }
            self.state = State::Paused;
        }
    }

    pub fn toggle(&mut self) {
        if self.state == State::Playing {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Jump to `ms`, keeping play/pause (a paused seek shows the new frame).
    pub fn seek(&mut self, ms: u64, play: bool) {
        let ms = ms.min(self.duration_ms.unwrap_or(u64::MAX));
        self.start(ms, play || self.state == State::Playing);
    }

    fn start(&mut self, ms: u64, play: bool) {
        self.session = None;
        self.error = None;
        self.position_ms = ms;
        match Session::start(self, ms, play) {
            Ok(session) => {
                self.session = Some(session);
                self.state = if play { State::Playing } else { State::Paused };
                self.apply_volume();
            }
            Err(error) => {
                self.error = Some(error);
                self.state = State::Paused;
            }
        }
    }

    fn take_due_frame(&mut self) -> Option<(Option<Frame>, Option<Duration>)> {
        let session = self.session.as_mut()?;
        let paused = self.state != State::Playing;
        let clock = if paused {
            self.position_ms
        } else {
            session.clock_ms()
        };
        let mut shown: Option<Frame> = None;
        loop {
            if session.next.is_none() && !session.video_done {
                match session.frames.try_recv() {
                    Ok(frame) => session.next = Some(frame),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => session.video_done = true,
                }
            }
            match &session.next {
                // Paused: show only the first frame at or after the seek.
                Some(frame) if frame.pts_ms <= clock || (paused && !session.shown_any) => {
                    if let Some(frame) = session.next.take()
                        && let Some(skipped) = shown.replace(frame)
                    {
                        let _ = session.recycle.try_send(skipped.pixels);
                    }
                    if paused {
                        break;
                    }
                }
                _ => break,
            }
        }
        if shown.is_some() {
            session.shown_any = true;
        }
        if paused {
            let next =
                (!session.shown_any && !session.video_done).then_some(Duration::from_millis(10));
            return Some((shown, next));
        }
        let audio_done = session.audio.as_ref().is_none_or(Audio::finished);
        if session.video_done && session.next.is_none() && audio_done {
            self.position_ms = self.duration_ms.unwrap_or(clock);
            self.session = None;
            self.state = State::Ended;
            return Some((shown, None));
        }
        // Audio ran out first (or muted looping video): keep time with wall clock.
        if audio_done && session.wall.is_none() {
            session.wall = Some((Instant::now(), clock));
        }
        let next = Some(match &session.next {
            Some(frame) => Duration::from_millis(frame.pts_ms.saturating_sub(clock).clamp(1, 40)),
            None => Duration::from_millis(10),
        });
        Some((shown, next))
    }

    /// Advance to the frame for the current time, handing it to `show`
    /// (its size and opaque BGRA pixels) and recycling its buffer afterward;
    /// returns when to redraw.
    pub fn update(&mut self, mut show: impl FnMut([usize; 2], &[u8])) -> Option<Duration> {
        let (shown, next) = self.take_due_frame()?;
        if let Some(frame) = shown {
            show(self.size, &frame.pixels);
            if let Some(session) = &self.session {
                let _ = session.recycle.try_send(frame.pixels);
            }
        }
        next
    }

    /// Like [`Self::update`], handing ownership of the decoded BGRA `Vec<u8>`
    /// to `show`.
    pub fn update_owned(&mut self, mut show: impl FnMut([usize; 2], Vec<u8>)) -> Option<Duration> {
        let (shown, next) = self.take_due_frame()?;
        if let Some(frame) = shown {
            show(self.size, frame.pixels);
        }
        next
    }

    /// Like [`Self::update_owned`], handing ownership of a [`RecycledFrame`]
    /// (opaque BGRA pixels) to `show` so wrappers like `glib::Bytes::from_owned`
    /// return the buffer to the decoder thread when dropped.
    pub fn update_recycled(
        &mut self,
        mut show: impl FnMut([usize; 2], RecycledFrame),
    ) -> Option<Duration> {
        let (shown, next) = self.take_due_frame()?;
        if let Some(frame) = shown {
            let recycle = self.session.as_ref().map(|session| session.recycle.clone());
            show(
                self.size,
                RecycledFrame {
                    pixels: Some(frame.pixels),
                    recycle,
                },
            );
        }
        next
    }
}

impl Session {
    fn start(player: &Player, start_ms: u64, play: bool) -> Result<Self, String> {
        let [width, height] = player.size;
        let seek = format!("{start_ms}ms");
        if player.audio_only {
            // No frames ever come: the picture is done from the start.
            let (_, frames) = mpsc::sync_channel(1);
            let (recycle, _) = mpsc::sync_channel(1);
            return Ok(Self {
                start_ms,
                frames,
                recycle,
                next: None,
                video_done: true,
                video: Arc::new(Mutex::new(None)),
                audio: Audio::start(player, &seek, play),
                wall: None,
                shown_any: false,
            });
        }
        let mut command = crate::ffmpeg::command(&player.binary);
        if crate::ffmpeg::is_helper(&player.binary) {
            command.args([
                "video",
                &player.input,
                &start_ms.to_string(),
                &width.to_string(),
                &height.to_string(),
                &player.fps.to_string(),
                if player.looping { "1" } else { "0" },
            ]);
        } else {
            command.args(["-loglevel", "error"]);
            if player.looping {
                command.args(["-stream_loop", "-1"]);
            }
            if start_ms > 0 {
                command.args(["-ss", &seek]);
            }
            command
                .args(["-i", &player.input])
                .args(["-map", "0:v:0", "-an", "-sn"])
                .args([
                    "-vf",
                    &format!("scale={width}:{height}:flags=bilinear,format=bgra"),
                ])
                .args(["-r", &format!("{}", player.fps), "-fps_mode", "cfr"])
                .args(["-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"]);
        }
        let mut video = command
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Could not start FFmpeg: {error}"))?;
        let stdout = video.stdout.take().ok_or("FFmpeg has no output")?;
        let (sender, frames) = mpsc::sync_channel(VIDEO_FRAMES);
        let (recycle, recycled) = mpsc::sync_channel(VIDEO_FRAMES + 2);
        let frame_bytes = width * height * 4;
        let interval = 1000.0 / f64::from(player.fps);
        std::thread::spawn(move || {
            read_frames(stdout, frame_bytes, start_ms, interval, sender, recycled)
        });
        let audio = if player.looping {
            None
        } else {
            Audio::start(player, &seek, play)
        };
        let wall = if audio.is_none() && play {
            Some((Instant::now(), start_ms))
        } else {
            None
        };
        Ok(Self {
            start_ms,
            frames,
            recycle,
            next: None,
            video_done: false,
            video: Arc::new(Mutex::new(Some(video))),
            audio,
            wall,
            shown_any: false,
        })
    }

    fn clock_ms(&self) -> u64 {
        if let Some((since, from)) = self.wall {
            return from + since.elapsed().as_millis() as u64;
        }
        match &self.audio {
            Some(audio) => self.start_ms + audio.played_ms(),
            None => self.start_ms,
        }
    }

    /// The player keeps the paused position; a wall clock simply stops.
    fn pause(&mut self) {
        if let Some(audio) = &self.audio {
            audio.command(AudioCommand::Pause);
        }
        self.wall = None;
    }

    fn resume(&mut self, at: u64) {
        match &self.audio {
            Some(audio) if !audio.finished() => audio.command(AudioCommand::Play),
            _ => self.wall = Some((Instant::now(), at)),
        }
    }
}

fn read_frames(
    mut stdout: impl Read,
    frame_bytes: usize,
    start_ms: u64,
    interval: f64,
    sender: SyncSender<Frame>,
    recycled: Receiver<Vec<u8>>,
) {
    for index in 0_u64.. {
        let mut pixels = match recycled.try_recv() {
            Ok(buf) if buf.len() == frame_bytes => buf,
            _ => vec![0; frame_bytes],
        };
        if stdout.read_exact(&mut pixels).is_err() {
            return;
        }
        let pts_ms = start_ms + (index as f64 * interval).round() as u64;
        if sender.send(Frame { pts_ms, pixels }).is_err() {
            return;
        }
    }
}

enum AudioCommand {
    Play,
    Pause,
    Volume(f32),
    Speed(f32),
}

/// The audio decoder plus a thread that owns the output device.
struct Audio {
    commands: mpsc::Sender<AudioCommand>,
    played: Arc<AtomicU64>,
    finished: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl Drop for Audio {
    fn drop(&mut self) {
        if let Some(child) = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            reap_child(child);
        }
        // Dropping `commands` ends the output thread.
    }
}

impl Audio {
    /// `None` when the decoder cannot start; a video without sound starts
    /// fine and finishes at once.
    fn start(player: &Player, seek: &str, play: bool) -> Option<Self> {
        let mut command = crate::ffmpeg::command(&player.binary);
        if crate::ffmpeg::is_helper(&player.binary) {
            let start = seek.trim_end_matches("ms");
            command.args(["audio", &player.input, start]);
        } else {
            command
                .args(["-loglevel", "error", "-ss", seek, "-i", &player.input])
                .args(["-map", "0:a:0?", "-vn", "-sn", "-ac", "2", "-ar", "48000"])
                .args(["-c:a", "pcm_f32le", "-f", "f32le", "pipe:1"]);
        }
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let (chunks_sender, chunks) = mpsc::sync_channel::<Vec<f32>>(AUDIO_CHUNKS);
        std::thread::spawn(move || read_pcm(stdout, chunks_sender));
        let played = Arc::new(AtomicU64::new(0));
        let finished = Arc::new(AtomicBool::new(false));
        let (commands, receiver) = mpsc::channel();
        let source = PcmSource {
            chunks,
            chunk: Vec::new(),
            at: 0,
            pending: 0,
            played: played.clone(),
            finished: finished.clone(),
        };
        let volume = if player.muted { 0.0 } else { player.volume };
        let speed = player.speed;
        std::thread::spawn(move || output(source, receiver, volume, speed, play));
        Some(Self {
            commands,
            played,
            finished,
            child: Arc::new(Mutex::new(Some(child))),
        })
    }

    fn command(&self, command: AudioCommand) {
        let _ = self.commands.send(command);
    }

    fn played_ms(&self) -> u64 {
        self.played.load(Ordering::Relaxed) * 1000 / (u64::from(SAMPLE_RATE) * u64::from(CHANNELS))
    }

    fn finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }
}

/// How long a paused player keeps its output device open. A paused rodio
/// sink still mixes silence, so the device (and this process) keeps waking
/// every few milliseconds; after this the device closes, and playing again
/// opens it and carries on from the same sample.
const RELEASE_PAUSED: Duration = Duration::from_secs(3);

/// Plays `source` on the default device until the commands sender drops.
/// The device opens on the first play and closes after [`RELEASE_PAUSED`]
/// paused; the decoder meanwhile waits on its full pipe.
fn output(
    source: PcmSource,
    commands: mpsc::Receiver<AudioCommand>,
    mut volume: f32,
    mut speed: f32,
    mut playing: bool,
) {
    let finished = source.finished.clone();
    let (back, returned) = mpsc::channel();
    let mut idle = Some(source);
    let mut device: Option<(rodio::OutputStream, Sink)> = None;
    loop {
        if playing && device.is_none() {
            let Some(source) = idle.take() else { return };
            let Ok(mut stream) = OutputStreamBuilder::open_default_stream() else {
                // No output device: the wall clock takes over.
                finished.store(true, Ordering::Relaxed);
                return;
            };
            stream.log_on_drop(false);
            let sink = Sink::connect_new(stream.mixer());
            sink.set_volume(volume);
            sink.set_speed(speed);
            sink.append(Returning {
                source: Some(source),
                back: back.clone(),
            });
            device = Some((stream, sink));
        }
        let command = if device.is_some() && !playing {
            match commands.recv_timeout(RELEASE_PAUSED) {
                Ok(command) => command,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // Dropping the stream drops the mixer and, with it, the
                    // source, which comes back unplayed past where it paused.
                    drop(device.take());
                    match returned.recv_timeout(Duration::from_secs(1)) {
                        Ok(source) => idle = Some(source),
                        Err(_) => {
                            finished.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match commands.recv() {
                Ok(command) => command,
                Err(_) => break,
            }
        };
        match command {
            AudioCommand::Play => playing = true,
            AudioCommand::Pause => playing = false,
            AudioCommand::Volume(level) => volume = level,
            AudioCommand::Speed(rate) => speed = rate,
        }
        if let Some((_, sink)) = &device {
            match command {
                AudioCommand::Play => sink.play(),
                AudioCommand::Pause => sink.pause(),
                AudioCommand::Volume(level) => sink.set_volume(level),
                AudioCommand::Speed(rate) => sink.set_speed(rate),
            }
        }
    }
    if let Some((_, sink)) = &device {
        sink.stop();
    }
}

/// The PCM source as rodio plays it, handed back through `back` when the
/// output it was appended to is dropped.
struct Returning {
    source: Option<PcmSource>,
    back: mpsc::Sender<PcmSource>,
}

impl Drop for Returning {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            let _ = self.back.send(source);
        }
    }
}

impl Iterator for Returning {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.source.as_mut()?.next()
    }
}

impl Source for Returning {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        CHANNELS
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn read_pcm(mut stdout: impl Read, sender: SyncSender<Vec<f32>>) {
    let mut bytes = vec![0_u8; CHUNK_SAMPLES * 4];
    loop {
        let mut filled = 0;
        while filled < bytes.len() {
            match stdout.read(&mut bytes[filled..]) {
                Ok(0) | Err(_) => break,
                Ok(read) => filled += read,
            }
        }
        // Whole stereo frames only.
        let usable = filled / 8 * 8;
        if usable > 0 {
            let samples = bytes[..usable]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|sample| f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]))
                .collect();
            if sender.send(samples).is_err() {
                return;
            }
        }
        if filled < bytes.len() {
            return;
        }
    }
}

/// Decoded PCM for rodio. Underruns play silence without advancing the
/// clock, so video waits for audio instead of drifting ahead.
struct PcmSource {
    chunks: Receiver<Vec<f32>>,
    chunk: Vec<f32>,
    at: usize,
    pending: u64,
    played: Arc<AtomicU64>,
    finished: Arc<AtomicBool>,
}

impl PcmSource {
    fn flush_played(&mut self) {
        if self.pending > 0 {
            self.played.fetch_add(self.pending, Ordering::Relaxed);
            self.pending = 0;
        }
    }
}

impl Drop for PcmSource {
    fn drop(&mut self) {
        self.flush_played();
    }
}

impl Iterator for PcmSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.at >= self.chunk.len() {
            self.flush_played();
            match self.chunks.try_recv() {
                Ok(chunk) => {
                    self.chunk = chunk;
                    self.at = 0;
                }
                Err(TryRecvError::Empty) => return Some(0.0),
                Err(TryRecvError::Disconnected) => {
                    self.finished.store(true, Ordering::Relaxed);
                    return None;
                }
            }
        }
        let sample = self.chunk.get(self.at).copied()?;
        self.at += 1;
        self.pending += 1;
        if self.pending >= PLAYED_BATCH || self.at >= self.chunk.len() {
            self.flush_played();
        }
        Some(sample)
    }
}

impl Source for PcmSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        CHANNELS
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// "1:05" / "1:02:03".
pub fn time_label(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_fit_the_viewer_without_enlarging_and_stay_even() {
        assert_eq!(output_size(3840, 2160, [1280.0, 800.0]), [1280, 720]);
        assert_eq!(output_size(1080, 1920, [1280.0, 800.0]), [450, 800]);
        assert_eq!(output_size(640, 360, [1920.0, 1080.0]), [640, 360]);
        assert_eq!(output_size(641, 361, [1920.0, 1080.0]), [642, 362]);
    }

    #[test]
    fn times_read_like_other_players() {
        assert_eq!(time_label(0), "0:00");
        assert_eq!(time_label(65_400), "1:05");
        assert_eq!(time_label(3_723_000), "1:02:03");
    }

    #[test]
    fn voice_playback_speeds_normalize_and_label() {
        assert_eq!(normalize_speed(0.5), 0.5);
        assert_eq!(normalize_speed(0.75), 0.75);
        assert_eq!(normalize_speed(1.0), 1.0);
        assert_eq!(normalize_speed(1.5), 1.5);
        assert_eq!(normalize_speed(2.0), 2.0);
        assert_eq!(normalize_speed(3.0), 1.0);
        assert_eq!(speed_label(0.5), "0.5×");
        assert_eq!(speed_label(0.75), "0.75×");
        assert_eq!(speed_label(1.0), "1×");
        assert_eq!(speed_label(1.5), "1.5×");
        assert_eq!(speed_label(2.0), "2×");
    }

    #[test]
    fn pcm_underruns_are_silent_and_do_not_advance_the_clock() {
        let (sender, chunks) = mpsc::sync_channel(4);
        let played = Arc::new(AtomicU64::new(0));
        let finished = Arc::new(AtomicBool::new(false));
        let mut source = PcmSource {
            chunks,
            chunk: Vec::new(),
            at: 0,
            pending: 0,
            played: played.clone(),
            finished: finished.clone(),
        };
        assert_eq!(source.next(), Some(0.0));
        assert_eq!(played.load(Ordering::Relaxed), 0);
        sender.send(vec![0.5, -0.5]).unwrap();
        assert_eq!(source.next(), Some(0.5));
        assert_eq!(source.next(), Some(-0.5));
        drop(sender);
        assert_eq!(source.next(), None);
        assert_eq!(played.load(Ordering::Relaxed), 2);
        assert!(finished.load(Ordering::Relaxed));
    }

    #[test]
    fn recycled_frame_returns_buffer_on_drop_and_is_send_static() {
        fn assert_bytes_owner<T: AsRef<[u8]> + Send + 'static>() {}
        assert_bytes_owner::<RecycledFrame>();

        let (tx, rx) = mpsc::sync_channel(2);
        let buf = vec![10, 20, 30, 255];
        let ptr = buf.as_ptr();
        let frame = RecycledFrame {
            pixels: Some(buf),
            recycle: Some(tx),
        };
        assert_eq!(frame.as_ref(), &[10, 20, 30, 255]);
        drop(frame);
        let returned = rx.try_recv().expect("buffer recycled on drop");
        assert_eq!(returned.as_ptr(), ptr);
    }

    /// Real decoding (`CAPER_FFMPEG`): frames arrive at the clip's size and
    /// rate, a seek starts at the new time, and the end is reached.
    #[test]
    #[ignore = "needs CAPER_FFMPEG (and CAPER_FFMPEG_FIXTURES with lavfi if it lacks it)"]
    fn decodes_frames_seeks_and_ends_with_a_real_ffmpeg() {
        let binary = crate::ffmpeg::binary().expect("set CAPER_FFMPEG");
        let path = std::env::temp_dir().join(format!("caper-player-{}.mp4", uuid::Uuid::new_v4()));
        let status = crate::ffmpeg::command(&crate::ffmpeg::fixture_binary())
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=30",
            ])
            .args(["-t", "1", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let mut shown = None;
        let mut player = Player::new(
            binary,
            path.to_string_lossy().into_owned(),
            320,
            240,
            Some(1000),
            Some(30.0),
            [160.0, 160.0],
        );
        assert_eq!(player.frame_size(), [160, 120]);
        // Paused at a time: decodes and shows just that frame.
        player.seek(500, false);
        let deadline = Instant::now() + Duration::from_secs(10);
        while shown.is_none() && Instant::now() < deadline {
            player.update(|size, _| shown = Some(size));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(player.state(), State::Paused);
        assert_eq!(shown, Some([160, 120]));
        assert_eq!(player.position_ms(), 500);
        // Playing (wall clock: no audio stream) reaches the end.
        player.play();
        let deadline = Instant::now() + Duration::from_secs(10);
        while player.state() != State::Ended && Instant::now() < deadline {
            player.update(|_, _| {});
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(player.state(), State::Ended);
        assert_eq!(player.position_ms(), 1000);
        std::fs::remove_file(path).unwrap();
    }
}
