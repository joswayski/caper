//! Live dictation (`GET /api/dictation/live`, a WebSocket): the words appear
//! while the person speaks. OpenRouter only transcribes whole clips, so the
//! server cuts the stream at pauses and transcribes each phrase as it ends,
//! and re-transcribes the phrase still being spoken about once a second.
//!
//! The client sends binary frames of 16 kHz mono 16-bit little-endian PCM and
//! `{"type":"done"}` when the person presses Done; closing the socket
//! discards. The server sends `{"type":"text","text":…}` with the whole
//! transcript so far whenever it changes, then `{"type":"done","text":…}` once
//! every phrase is transcribed, or `{"type":"failed"}` when one could not be
//! (the client then sends its recording to `POST /api/dictation`).
use super::{MAX_SECONDS, MAX_TEXT_CHARS, record};
use crate::ai::Ai;
use axum::extract::ws::{Message, WebSocket};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};
use tokio::{sync::Semaphore, task::JoinSet, time::Instant};

pub(super) const RATE: u32 = 16_000;
/// One level reading: 20 ms.
const FRAME: usize = 320;
/// A pause this long (500 ms) ends a phrase.
const END_SILENCE: usize = 25;
/// Of the pause, this much (200 ms) stays at the end of the phrase.
const KEEP_SILENCE: usize = 10;
/// Phrases with less speech than this (160 ms), such as a click, are dropped.
const MIN_SPEECH: usize = 8;
/// Before any speech, only this much (300 ms) lead-in is kept.
const LEAD_IN: usize = 15;
/// A phrase this long (12 s) without a pause is cut at the quietest moment of
/// its last 1.5 s.
const MAX_PHRASE: usize = 600;
const CUT_WINDOW: usize = 75;
/// The phrase being spoken is re-transcribed after this much more audio (1 s).
const INTERIM_EVERY: usize = 50;
/// Readings quieter than this (about −52 dBFS) are never speech.
const MIN_LEVEL: f32 = 0.0025;
/// Speech is this many times louder than the running noise floor.
const OVER_FLOOR: f32 = 3.0;
/// Nothing from the client for this long ends the session.
const IDLE: Duration = Duration::from_secs(30);
/// After Done, the last phrases get this long to come back.
const FINISH: Duration = Duration::from_secs(60);
/// Two seconds of audio per frame is plenty; clients send 20 to 250 ms.
pub(super) const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Total 16 kHz samples allowed across a single live dictation session.
const MAX_SAMPLES: usize = MAX_SECONDS as usize * RATE as usize;
/// Clients stream at real time (~16 kHz); allow a generous initial burst for
/// audio buffered while connecting, without letting a fast sender blast 10
/// minutes of crafted phrases in milliseconds.
const PACING_BURST_SECONDS: u64 = 15;
/// Maximum transcribed phrases per live dictation session (a 10-minute session
/// averages well under one phrase every five seconds).
const MAX_PHRASES: usize = 120;

fn allowed_samples(elapsed: Duration) -> usize {
    let allowed_ms = elapsed
        .as_millis()
        .saturating_add(u128::from(PACING_BURST_SECONDS) * 1_000);
    let samples = allowed_ms.saturating_mul(u128::from(RATE)) / 1_000;
    usize::try_from(samples)
        .unwrap_or(usize::MAX)
        .min(MAX_SAMPLES)
}

/// Cuts a stream of samples into phrases at pauses.
pub(super) struct Endpointer {
    /// The phrase being spoken, in whole frames.
    open: Vec<i16>,
    /// Whether each of its frames is speech, and its level.
    frames: Vec<(bool, f32)>,
    /// Samples short of a whole frame.
    partial: Vec<i16>,
    floor: f32,
}

impl Default for Endpointer {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            frames: Vec::new(),
            partial: Vec::new(),
            floor: MIN_LEVEL / OVER_FLOOR,
        }
    }
}

impl Endpointer {
    /// Adds samples; returns the phrases they ended, oldest first.
    pub(super) fn push(&mut self, samples: &[i16]) -> Vec<Vec<i16>> {
        self.partial.extend_from_slice(samples);
        let whole = self.partial.len() / FRAME * FRAME;
        let pending: Vec<i16> = self.partial.drain(..whole).collect();
        pending
            .as_chunks::<FRAME>()
            .0
            .iter()
            .filter_map(|frame| self.frame(frame))
            .collect()
    }

    /// Ends the stream: the last phrase, if it had speech.
    pub(super) fn finish(&mut self) -> Option<Vec<i16>> {
        self.partial.clear();
        self.close(self.frames.len())
    }

    /// The phrase being spoken, once it has speech, and its length in frames.
    pub(super) fn speaking(&self) -> Option<(&[i16], usize)> {
        (self.speech() >= MIN_SPEECH).then_some((&self.open, self.frames.len()))
    }

    fn speech(&self) -> usize {
        self.frames.iter().filter(|(speech, _)| *speech).count()
    }

    fn frame(&mut self, frame: &[i16]) -> Option<Vec<i16>> {
        let energy: f64 = frame.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        let level = ((energy / frame.len() as f64).sqrt() / 32_768.0) as f32;
        let speech = level > (self.floor * OVER_FLOOR).max(MIN_LEVEL);
        // The floor follows quiet at once and loudness only over tens of
        // seconds, so a phrase of speech never becomes the floor but a room
        // that got louder eventually does.
        self.floor = if level < self.floor {
            level.max(1e-5)
        } else {
            self.floor + (level - self.floor) * 0.0002
        };
        self.open.extend_from_slice(frame);
        self.frames.push((speech, level));
        if !self.frames.iter().any(|(speech, _)| *speech) {
            if self.frames.len() > LEAD_IN {
                self.open.drain(..FRAME);
                self.frames.remove(0);
            }
            return None;
        }
        let silence = self
            .frames
            .iter()
            .rev()
            .take_while(|(speech, _)| !speech)
            .count();
        if silence >= END_SILENCE {
            return self.close(self.frames.len() - silence + KEEP_SILENCE);
        }
        if self.frames.len() >= MAX_PHRASE {
            let from = self.frames.len() - CUT_WINDOW;
            let quietest = (from..self.frames.len())
                .min_by(|&a, &b| self.frames[a].1.total_cmp(&self.frames[b].1))
                .unwrap_or(from);
            return self.close(quietest + 1);
        }
        None
    }

    /// Ends the phrase after `frames` frames; the rest starts the next one.
    fn close(&mut self, frames: usize) -> Option<Vec<i16>> {
        let rest = self.open.split_off(frames * FRAME);
        let rest_frames = self.frames.split_off(frames);
        let speech = self.speech();
        let phrase = std::mem::replace(&mut self.open, rest);
        self.frames = rest_frames;
        (speech >= MIN_SPEECH).then_some(phrase)
    }
}

/// A 16 kHz mono 16-bit WAV file of `samples`.
pub(super) fn wav(samples: &[i16]) -> Vec<u8> {
    let data = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
    let mut file = Vec::with_capacity(44 + samples.len() * 2);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + data).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&RATE.to_le_bytes());
    file.extend_from_slice(&(RATE * 2).to_le_bytes());
    file.extend_from_slice(&2u16.to_le_bytes());
    file.extend_from_slice(&16u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        file.extend_from_slice(&sample.to_le_bytes());
    }
    file
}

#[derive(Default)]
struct Phrase {
    text: Option<String>,
    /// What the phrase said while it was still being spoken.
    interim: Option<String>,
    failed: bool,
}

/// A transcription that came back: `phrase` is its index (the open phrase's
/// index is the number of phrases ended before it).
struct Transcribed {
    phrase: usize,
    interim: bool,
    text: Option<String>,
}

/// Maximum queued/in-flight transcription tasks per live dictation session.
const MAX_QUEUED_TASKS: usize = 32;
/// Maximum total AI transcription requests (final + interim) per live session.
const MAX_TRANSCRIPTIONS: usize = 160;
/// How often a long-lived live dictation socket rechecks session revocation.
const SESSION_CHECK_INTERVAL: Duration = Duration::from_secs(60);

async fn session_active(pool: &PgPool, user_id: i64, token_hash: &[u8]) -> bool {
    if token_hash.is_empty() {
        return true;
    }
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (
             SELECT 1 FROM public.account_sessions a JOIN public.users u ON u.id = a.user_id
             WHERE a.token_hash = $1 AND a.user_id = $2 AND a.revoked_at IS NULL AND a.expires_at > now()
               AND u.deleted_at IS NULL)",
    )
    .bind(token_hash)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .unwrap_or(false)
}

pub(super) async fn serve(
    mut socket: WebSocket,
    ai: Ai,
    pool: PgPool,
    user_id: i64,
    token_hash: Vec<u8>,
) {
    let mut tasks = JoinSet::<Transcribed>::new();
    let limit = Arc::new(Semaphore::new(4));
    let mut transcriptions_started = 0usize;
    let mut transcribe =
        |tasks: &mut JoinSet<Transcribed>, phrase: usize, interim: bool, samples: &[i16]| -> bool {
            if tasks.len() >= MAX_QUEUED_TASKS || transcriptions_started >= MAX_TRANSCRIPTIONS {
                return false;
            }
            transcriptions_started += 1;
            let (ai, pool, limit) = (ai.clone(), pool.clone(), limit.clone());
            let audio = wav(samples);
            tasks.spawn(async move {
                let _permit = limit.acquire_owned().await.ok();
                let source = json!({"dictation": "live", "phrase": phrase, "interim": interim});
                let (text, calls) = ai.transcribe(&audio, "wav", source).await;
                record(&pool, calls).await;
                Transcribed {
                    phrase,
                    interim,
                    text,
                }
            });
            true
        };
    let mut endpointer = Endpointer::default();
    let mut phrases: Vec<Phrase> = Vec::new();
    let mut open_interim: Option<String> = None;
    let mut interim_busy = false;
    let mut interim_frames = 0;
    let mut received = 0usize;
    let mut shown = String::new();
    let mut finishing: Option<Instant> = None;
    let started = Instant::now();
    let session_deadline = started + Duration::from_secs(MAX_SECONDS + 120);
    let mut next_session_check = started + SESSION_CHECK_INTERVAL;
    loop {
        if finishing.is_some() && phrases.iter().all(|p| p.text.is_some() || p.failed) {
            let message = if phrases.iter().any(|p| p.failed) {
                json!({"type": "failed"})
            } else {
                json!({"type": "done", "text": transcript(&phrases, None)})
            };
            let _ = socket.send(Message::text(message.to_string())).await;
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
        if Instant::now() >= next_session_check {
            if !session_active(&pool, user_id, &token_hash).await {
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
            next_session_check = Instant::now() + SESSION_CHECK_INTERVAL;
        }
        let deadline = finishing
            .map_or(Instant::now() + IDLE, |at| at + FINISH)
            .min(session_deadline);
        tokio::select! {
            // Keep polling even while finishing so a client disconnect aborts
            // in-flight transcription tasks immediately instead of waiting 60s.
            message = socket.recv() => {
                let Some(Ok(message)) = message else { return };
                match message {
                    Message::Close(_) => return,
                    Message::Ping(_) | Message::Pong(_) => {}
                    _ if finishing.is_some() => {}
                    Message::Binary(bytes) => {
                        if bytes.len() % 2 != 0 {
                            return;
                        }
                        let sample_count = bytes.len() / 2;
                        // Past the limit (clients stop at ten minutes) or phrase cap, audio is ignored.
                        if received.saturating_add(sample_count) > MAX_SAMPLES
                            || phrases.len() >= MAX_PHRASES
                        {
                            continue;
                        }
                        // Refuse audio arriving far faster than real time.
                        if received.saturating_add(sample_count) > allowed_samples(started.elapsed()) {
                            return;
                        }
                        let samples: Vec<i16> = bytes
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|pair| i16::from_le_bytes(*pair))
                            .collect();
                        received += samples.len();
                        for phrase in endpointer.push(&samples) {
                            if phrases.len() >= MAX_PHRASES {
                                break;
                            }
                            if !transcribe(&mut tasks, phrases.len(), false, &phrase) {
                                let _ = socket
                                    .send(Message::text(json!({"type": "failed"}).to_string()))
                                    .await;
                                return;
                            }
                            phrases.push(Phrase {
                                interim: open_interim.take(),
                                ..Phrase::default()
                            });
                            interim_frames = 0;
                        }
                        if phrases.len() < MAX_PHRASES
                            && let Some((open, frames)) = endpointer.speaking()
                            && !interim_busy
                            && frames >= interim_frames + INTERIM_EVERY
                            && transcribe(&mut tasks, phrases.len(), true, open)
                        {
                            interim_busy = true;
                            interim_frames = frames;
                        }
                    }
                    Message::Text(text) => {
                        let done = serde_json::from_str::<Value>(&text)
                            .is_ok_and(|v| v["type"] == "done");
                        if !done {
                            return;
                        }
                        if phrases.len() < MAX_PHRASES
                            && let Some(phrase) = endpointer.finish()
                        {
                            if !transcribe(&mut tasks, phrases.len(), false, &phrase) {
                                let _ = socket
                                    .send(Message::text(json!({"type": "failed"}).to_string()))
                                    .await;
                                return;
                            }
                            phrases.push(Phrase {
                                interim: open_interim.take(),
                                ..Phrase::default()
                            });
                        }
                        open_interim = None;
                        finishing = Some(Instant::now());
                    }
                }
            }
            Some(Ok(result)) = tasks.join_next(), if !tasks.is_empty() => {
                if result.interim {
                    interim_busy = false;
                    if result.phrase == phrases.len() {
                        if finishing.is_none() {
                            open_interim = result.text;
                        }
                    } else if let Some(phrase) = phrases.get_mut(result.phrase)
                        && phrase.text.is_none()
                        && result.text.is_some()
                    {
                        phrase.interim = result.text;
                    }
                } else if let Some(phrase) = phrases.get_mut(result.phrase) {
                    match result.text {
                        Some(text) => phrase.text = Some(text),
                        None => phrase.failed = true,
                    }
                }
            }
            () = tokio::time::sleep_until(deadline) => {
                if finishing.is_some() {
                    let message = json!({"type": "failed"}).to_string();
                    let _ = socket.send(Message::text(message)).await;
                }
                return;
            }
        }
        let now = transcript(&phrases, open_interim.as_deref());
        if now != shown && finishing.is_none() {
            let message = json!({"type": "text", "text": now}).to_string();
            if socket.send(Message::text(message)).await.is_err() {
                return;
            }
            shown = now;
        }
    }
}

/// The words so far: each ended phrase's text (or, until it is back, what it
/// said while being spoken), then the open phrase's.
fn transcript(phrases: &[Phrase], open: Option<&str>) -> String {
    let mut text = String::new();
    let parts = phrases
        .iter()
        .filter_map(|p| p.text.as_deref().or(p.interim.as_deref()))
        .chain(open);
    for part in parts.map(str::trim).filter(|p| !p.is_empty()) {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(part);
    }
    text.chars().take(MAX_TEXT_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `seconds` of a 220 Hz tone at `amplitude` (0 is silence).
    fn tone(seconds: f32, amplitude: f32) -> Vec<i16> {
        let count = (seconds * RATE as f32) as usize;
        (0..count)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                (amplitude * 32_767.0 * (t * 220.0 * std::f32::consts::TAU).sin()) as i16
            })
            .collect()
    }

    fn seconds(samples: &[i16]) -> f32 {
        samples.len() as f32 / RATE as f32
    }

    #[test]
    fn pauses_end_phrases_and_silence_is_never_sent() {
        let mut endpointer = Endpointer::default();
        // Room noise (−60 dBFS) never opens a phrase however long it runs.
        let noise = tone(5.0, 0.001);
        assert!(endpointer.push(&noise).is_empty());
        assert!(endpointer.speaking().is_none());
        // Speech, then a pause shorter than a phrase break: still one phrase.
        let mut stream = tone(1.0, 0.2);
        stream.extend(tone(0.3, 0.001));
        stream.extend(tone(0.8, 0.2));
        assert!(endpointer.push(&stream).is_empty());
        let (_, frames) = endpointer.speaking().expect("speaking");
        // Lead-in (0.3 s) + 2.1 s.
        assert_eq!(frames, 15 + 105);
        // A real pause ends it, keeping 200 ms of the pause.
        let phrases = endpointer.push(&tone(0.6, 0.001));
        assert_eq!(phrases.len(), 1);
        assert!(
            (seconds(&phrases[0]) - 2.6).abs() < 0.03,
            "{}",
            seconds(&phrases[0])
        );
        // Delivered in odd-sized pieces, the next phrase is cut the same way.
        let mut next = tone(0.5, 0.2);
        next.extend(tone(0.6, 0.001));
        let ended: Vec<_> = next.chunks(333).flat_map(|c| endpointer.push(c)).collect();
        assert_eq!(ended.len(), 1);
        // The rest of the previous pause (0.3 s) leads in.
        assert!(
            (seconds(&ended[0]) - 1.0).abs() < 0.03,
            "{}",
            seconds(&ended[0])
        );
        // A click is not a phrase, and nothing is left to finish.
        let mut click = tone(0.06, 0.5);
        click.extend(tone(0.6, 0.001));
        assert!(endpointer.push(&click).is_empty());
        assert!(endpointer.finish().is_none());
    }

    #[test]
    fn long_speech_is_cut_at_its_quietest_moment_and_finish_keeps_the_rest() {
        let mut endpointer = Endpointer::default();
        // 11 s of speech, a 0.2 s dip (too short to end the phrase), more speech.
        let mut stream = tone(11.0, 0.2);
        stream.extend(tone(0.2, 0.02));
        stream.extend(tone(3.0, 0.2));
        let phrases = endpointer.push(&stream);
        assert_eq!(phrases.len(), 1);
        // Cut inside the dip: 11 s plus at most the dip.
        let cut = seconds(&phrases[0]);
        assert!((11.0..=11.2).contains(&cut), "{cut}");
        let last = endpointer.finish().expect("the rest");
        assert!((seconds(&last) + cut - 14.2).abs() < 0.03);
    }

    #[test]
    fn the_transcript_uses_finished_text_then_interim_text() {
        let phrases = [
            Phrase {
                text: Some(" Hello there. ".into()),
                interim: Some("hello".into()),
                failed: false,
            },
            Phrase {
                text: None,
                interim: Some("how are".into()),
                failed: false,
            },
            Phrase::default(),
        ];
        assert_eq!(
            transcript(&phrases, Some("you doing")),
            "Hello there. how are you doing"
        );
        assert_eq!(transcript(&[], None), "");
    }

    #[test]
    fn wav_header_describes_the_samples() {
        let file = wav(&[1, -1, 256]);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()), 36 + 6);
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()), 6);
        assert_eq!(&file[44..], &[1, 0, 0xff, 0xff, 0, 1]);
    }

    #[test]
    fn pacing_allows_initial_burst_and_caps_at_session_limit() {
        let burst = PACING_BURST_SECONDS as usize * RATE as usize;
        assert_eq!(allowed_samples(Duration::ZERO), burst);
        assert_eq!(
            allowed_samples(Duration::from_secs(10)),
            burst + 10 * RATE as usize
        );
        assert_eq!(allowed_samples(Duration::from_secs(3600)), MAX_SAMPLES);
        assert_eq!(allowed_samples(Duration::MAX), MAX_SAMPLES);
    }
}
