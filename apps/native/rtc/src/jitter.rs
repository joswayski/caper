//! An adaptive jitter buffer for one Opus stream: holds packets just long
//! enough to ride out the network's jitter, decodes them in order, and
//! conceals losses (Opus in-band FEC from the next packet when it arrived,
//! Opus PLC when it did not).
//!
//! The playout device pulls 10 ms at a time. The target delay follows the
//! 95th percentile of recent arrival jitter, as libwebrtc's NetEq does.
//! When the packet whose turn it is has not arrived, `fill` decides as
//! NetEq does: with nothing queued it may only be late, so concealment
//! plays in place and the packet plays when it comes; once a later packet
//! is queued it was lost, and the later packet's in-band FEC rebuilds it or
//! concealment covers it. The buffer level, smoothed over about half a
//! second, steers the delay toward the target by repeating or removing one
//! pitch period of decoded speech at a time (`stretch`), never a whole
//! frame. A buffer empty for `MAX_BUFFER_MS` rebuffers.
//!
//! Decoding uses libopus's deep packet loss concealment and OSCE
//! enhancement (see `audio::OpusDecoder`).

use crate::audio::{FRAME, OpusDecoder, RATE, packet_samples};
use crate::stretch::{self, stretch};
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

const MS: u64 = (RATE / 1000) as u64;
/// The least delay kept: a 20 ms packet plus a little scheduling jitter.
/// (20 ms cost 0.2 PESQ under loss in the comparison runs; 30 ms only
/// added delay.)
const MIN_TARGET_MS: u64 = 25;
/// Margin over the 95th-percentile lateness.
const TARGET_MARGIN_MS: u64 = 10;
/// The smoothed level stretches only this far below the target, and
/// shrinks this far above it: in between, playout leaves speech alone.
/// While packets keep arriving too late to play (`LATE_TO_GROW` of the
/// last `WINDOW`), the level grows as soon as it is `GROW_BELOW_LATE_MS`
/// short, since rebuilding every late packet from FEC sounds worse than a
/// little more delay.
const GROW_BELOW_MS: f64 = 50.0;
const GROW_BELOW_LATE_MS: f64 = 0.0;
const LATE_TO_GROW: usize = 10;
const SHRINK_ABOVE_MS: f64 = 20.0;
const MAX_TARGET_MS: u64 = 250;
/// Packets kept for the jitter estimate: about two seconds of 20 ms packets.
const WINDOW: usize = 100;
/// Concealment an empty buffer plays before it falls silent.
const MAX_CONCEAL_MS: u64 = 80;
/// Beyond this the oldest packets go, whatever they hold; an empty buffer
/// silent this long rebuffers, and a gap this long in the timestamps is a
/// discontinuity to skip, not audio to conceal.
const MAX_BUFFER_MS: u64 = 1_000;
/// Weight of the newest level in the smoothed one, per 10 ms pull.
const LEVEL_SMOOTHING: f64 = 0.02;
/// Concealment granularity: Opus decodes in multiples of 2.5 ms.
const PLC_STEP: usize = FRAME / 4;
/// Pulls between two stretches; fewer while packets keep arriving late.
const STRETCH_INTERVAL: u32 = 5;
const LATE_STRETCH_INTERVAL: u32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JitterStats {
    pub packets: u64,
    /// Arrived after their time had already been played or concealed.
    pub late: u64,
    /// Samples per channel rebuilt from the next packet's FEC.
    pub fec_samples: u64,
    /// Samples per channel made up by packet loss concealment, as
    /// libwebrtc's `concealedSamples`.
    pub concealed_samples: u64,
    /// Audio removed to shorten the delay, one pitch period at a time.
    pub accelerated_ms: u64,
    /// Audio repeated to grow the delay toward its target.
    pub stretched_ms: u64,
    /// Times the buffer ran dry and started over.
    pub rebuffers: u64,
    pub target_ms: u64,
    pub level_ms: u64,
    /// How long each played 10 ms frame waited since its packet arrived
    /// until it started playing, summed over `waited_frames`.
    pub wait_ms_total: u64,
    pub waited_frames: u64,
    /// libwebrtc's `jitterBufferDelay` and `jitterBufferEmittedCount`, as
    /// NetEq counts them: for each packet decoded, its wait from arrival to
    /// decoding times its samples, and the samples. Concealment and FEC
    /// count in neither. Lower than `wait_ms_total` by the decoded audio
    /// still queued to play.
    pub decode_wait_ms_samples: u64,
    pub decoded_samples: u64,
}

pub struct JitterBuffer {
    /// Samples per channel concealed in place while nothing was queued,
    /// not yet known to stand for lost audio or for a late packet.
    owed: u64,
    decoder: OpusDecoder,
    channels: usize,
    /// Encoded packets by RTP timestamp.
    packets: BTreeMap<u64, Vec<u8>>,
    /// When recent packets arrived, by RTP timestamp, for `wait_ms_total`.
    arrivals: BTreeMap<u64, Instant>,
    /// The playout clock at the current pull.
    now: Instant,
    /// `stats.packets` when each recent late packet arrived.
    recent_late: VecDeque<u64>,
    /// RTP time of the next sample to decode; `None` while buffering.
    next: Option<u64>,
    decoded: VecDeque<i16>,
    /// Arrival time minus RTP time, in ms, for recent packets.
    transit: VecDeque<i64>,
    epoch: Instant,
    target_ms: u64,
    /// Samples per channel concealed since the buffer last ran dry of
    /// anything to decode.
    concealed_run: u64,
    /// The last audio queued was concealment, so what follows fades in.
    expanding: bool,
    /// Buffer level smoothed over recent pulls; `None` while buffering.
    smoothed_ms: Option<f64>,
    /// Pulls until the next stretch may happen.
    stretch_wait: u32,
    scratch: Vec<i16>,
    stats: JitterStats,
}

impl JitterBuffer {
    pub fn new(channels: usize) -> Result<Self, String> {
        Ok(Self {
            owed: 0,
            decoder: OpusDecoder::new(channels)?,
            channels: channels.clamp(1, 2),
            packets: BTreeMap::new(),
            arrivals: BTreeMap::new(),
            now: Instant::now(),
            recent_late: VecDeque::new(),
            next: None,
            decoded: VecDeque::new(),
            transit: VecDeque::new(),
            epoch: Instant::now(),
            target_ms: MIN_TARGET_MS,
            concealed_run: 0,
            expanding: false,
            smoothed_ms: None,
            stretch_wait: 0,
            // Opus packets are at most 120 ms.
            scratch: vec![0; 5_760 * 2],
            stats: JitterStats::default(),
        })
    }

    pub fn stats(&self) -> JitterStats {
        JitterStats {
            target_ms: self.target_ms,
            level_ms: self.level_ms(),
            ..self.stats
        }
    }

    /// Adds one packet. `rtp_time` is the extended 48 kHz RTP timestamp.
    pub fn push(&mut self, rtp_time: u64, arrived: Instant, packet: &[u8]) {
        self.stats.packets += 1;
        // Late packets count toward the jitter estimate first: they are
        // exactly the lateness the delay has to grow to cover.
        let arrived_ms = arrived.saturating_duration_since(self.epoch).as_millis() as i64;
        self.transit.push_back(arrived_ms - (rtp_time / MS) as i64);
        if self.transit.len() > WINDOW {
            self.transit.pop_front();
        }
        self.retarget();
        if self.next.is_some_and(|next| rtp_time < next) {
            self.stats.late += 1;
            self.recent_late.push_back(self.stats.packets);
            return;
        }
        self.packets.insert(rtp_time, packet.to_vec());
        self.arrivals.insert(rtp_time, arrived);
        while self.arrivals.len() > WINDOW {
            self.arrivals.pop_first();
        }
        while self.buffered_span_ms() > MAX_BUFFER_MS {
            self.packets.pop_first();
            if let (Some(next), Some((&first, _))) = (self.next, self.packets.first_key_value()) {
                self.next = Some(next.max(first));
            }
        }
    }

    /// Target delay: how late a packet arrives beyond the earliest one in
    /// the window, at the 95th percentile, plus one 10 ms frame of margin.
    fn retarget(&mut self) {
        let Some(&min) = self.transit.iter().min() else {
            return;
        };
        let mut late: Vec<u64> = self.transit.iter().map(|t| (t - min) as u64).collect();
        late.sort_unstable();
        let p95 = late[(late.len() * 95 / 100).min(late.len() - 1)];
        self.target_ms = (p95 + TARGET_MARGIN_MS).clamp(MIN_TARGET_MS, MAX_TARGET_MS);
    }

    fn buffered_span_ms(&self) -> u64 {
        match (
            self.packets.first_key_value(),
            self.packets.last_key_value(),
        ) {
            (Some((first, _)), Some((last, packet))) => {
                let start = self.next.unwrap_or(*first).min(*first);
                let tail = packet_samples(packet).unwrap_or(960) as u64;
                (last + tail).saturating_sub(start) / MS
            }
            _ => 0,
        }
    }

    fn level_ms(&self) -> u64 {
        self.buffered_span_ms() + (self.decoded.len() / self.channels) as u64 / MS
    }

    /// The next 10 ms of audio, interleaved when stereo.
    pub fn pull(&mut self) -> Vec<i16> {
        self.pull_at(Instant::now())
    }

    /// `pull` on a given playout clock, for replaying recorded arrivals.
    pub fn pull_at(&mut self, now: Instant) -> Vec<i16> {
        self.now = now;
        let frame = FRAME * self.channels;
        if self.next.is_none() {
            // Start once the target's worth is here, or the first packet
            // has waited that long (what follows it may be lost).
            let waited = self.packets.first_key_value().and_then(|(ts, _)| {
                let arrived = self.arrivals.get(ts)?;
                Some(now.saturating_duration_since(*arrived).as_millis() as u64)
            });
            if self.buffered_span_ms() < self.target_ms && waited.is_none_or(|w| w < self.target_ms)
            {
                return vec![0; frame];
            }
            self.next = self.packets.first_key_value().map(|(ts, _)| *ts);
        }
        let level = self.level_ms() as f64;
        let smoothed = self
            .smoothed_ms
            .map_or(level, |s| s + (level - s) * LEVEL_SMOOTHING);
        self.smoothed_ms = Some(smoothed);
        while self
            .recent_late
            .front()
            .is_some_and(|&at| at + (WINDOW as u64) < self.stats.packets)
        {
            self.recent_late.pop_front();
        }
        let late = self.recent_late.len() >= LATE_TO_GROW;
        let grow_below = if late {
            GROW_BELOW_LATE_MS
        } else {
            GROW_BELOW_MS
        };
        let low = self.target_ms as f64 - grow_below;
        let high = self.target_ms as f64 + SHRINK_ABOVE_MS;
        self.stretch_wait = self.stretch_wait.saturating_sub(1);
        if self.stretch_wait == 0 && (smoothed < low || smoothed > high) {
            self.stretch(smoothed < low);
            if late && smoothed < low {
                self.stretch_wait = self.stretch_wait.min(LATE_STRETCH_INTERVAL);
            }
        }
        self.fill(frame);
        // The frame about to play starts this far before `next`.
        if let Some(next) = self.next
            && self.decoded.len() >= frame
        {
            let playing = next.saturating_sub((self.decoded.len() / self.channels) as u64);
            if let Some((ts, arrived)) = self.arrivals.range(..=playing).next_back()
                && playing < ts + 960
            {
                self.stats.waited_frames += 1;
                self.stats.wait_ms_total +=
                    now.saturating_duration_since(*arrived).as_millis() as u64;
            }
        }
        if self.decoded.len() < frame {
            // Ran dry beyond what concealment may cover: start over.
            self.stats.rebuffers += 1;
            self.next = None;
            self.smoothed_ms = None;
            self.decoded.clear();
            self.concealed_run = 0;
            self.owed = 0;
            self.expanding = false;
            self.decoder.reset();
            return vec![0; frame];
        }
        self.decoded.drain(..frame).collect()
    }

    /// Repeats or removes one pitch period at the front of the decoded
    /// audio, decoding ahead only packets that are already here.
    fn stretch(&mut self, lengthen: bool) {
        let span = stretch::SPAN * self.channels;
        while self.decoded.len() < span
            && self
                .next
                .is_some_and(|next| self.packets.contains_key(&next))
        {
            self.fill(self.decoded.len() + 1);
        }
        let head: Vec<i16> = self
            .decoded
            .range(..span.min(self.decoded.len()))
            .copied()
            .collect();
        let Some((used, out)) = stretch(&head, self.channels, lengthen) else {
            return;
        };
        let change = used.abs_diff(out.len() / self.channels) as f64 / MS as f64;
        self.decoded.drain(..used * self.channels);
        for sample in out.into_iter().rev() {
            self.decoded.push_front(sample);
        }
        if lengthen {
            self.stats.stretched_ms += change.round() as u64;
        } else {
            self.stats.accelerated_ms += change.round() as u64;
        }
        // The level just moved; don't let the smoothed one ask again.
        let signed = if lengthen { change } else { -change };
        self.smoothed_ms = self.smoothed_ms.map(|s| s + signed);
        self.stretch_wait = STRETCH_INTERVAL;
    }

    /// Decodes until `want` samples are ready. When the packet whose turn
    /// it is has not arrived, this does what NetEq's decision logic does:
    /// - nothing is queued: conceal in place, without moving on. It may only
    ///   be late, and then it plays when it comes; the delay grows by the
    ///   wait, which is what this network needs (accelerate sheds it later).
    /// - a later packet is queued: whatever concealment already played in
    ///   place stands for the slots before it, which proved lost. The rest
    ///   comes from that packet's in-band FEC when it carries the slot just
    ///   before it, or else from more concealment, moving on.
    ///
    /// So waiting costs no delay when a packet was lost, only when it was
    /// late. Concealment runs in 2.5 ms steps, only as far as needed now,
    /// and what follows it is crossfaded in (NetEq's merge). A buffer that
    /// stays empty past `MAX_BUFFER_MS` gives up and rebuffers.
    fn fill(&mut self, want: usize) {
        while self.decoded.len() < want {
            let Some(next) = self.next else { return };
            if let Some(packet) = self.packets.remove(&next) {
                let size = packet_samples(&packet).unwrap_or(0);
                if self.play(&packet, size.max(FRAME), false, 0) {
                    if let Some(arrived) = self.arrivals.get(&next) {
                        let waited =
                            self.now.saturating_duration_since(*arrived).as_millis() as u64;
                        self.stats.decode_wait_ms_samples += waited * size as u64;
                        self.stats.decoded_samples += size as u64;
                    }
                    self.next = Some(next + size as u64);
                    // It was late, not lost: the wait was real delay.
                    self.owed = 0;
                    continue;
                }
                // Undecodable: treat it as lost.
            }
            let following = self
                .packets
                .range(next..)
                .next()
                .map(|(ts, p)| (*ts, p.clone()));
            let short = (want - self.decoded.len()).div_ceil(self.channels);
            let n = short.div_ceil(PLC_STEP).clamp(1, FRAME / PLC_STEP) * PLC_STEP;
            let Some((ts, packet)) = following else {
                if self.owed >= MAX_BUFFER_MS * MS {
                    return;
                }
                if self.concealed_run < MAX_CONCEAL_MS * MS {
                    self.conceal(n);
                    self.concealed_run += n as u64;
                } else {
                    // Concealment this long only drones: keep the clock
                    // running in silence.
                    self.scratch[..n * self.channels].fill(0);
                    self.emit(0, n);
                }
                self.owed += n as u64;
                continue;
            };
            if ts - next >= MAX_BUFFER_MS * MS {
                self.next = Some(ts);
                self.owed = 0;
                continue;
            }
            let size = packet_samples(&packet).unwrap_or(0) as u64;
            let fec_from = if size > 0 {
                ts.saturating_sub(size)
            } else {
                ts
            };
            if self.owed > 0 {
                // Concealment already played stands for the lost slots up to
                // the FEC; any beyond that was lateness, delay already added.
                let covered = self.owed.min(fec_from.saturating_sub(next));
                self.next = Some(next + covered);
                self.owed = 0;
                continue;
            }
            // The FEC rebuilds the slot right before the packet. (Rebuilding
            // only the rest of a slot whose start was concealed scored worse.)
            if size > 0 && fec_from == next && self.play(&packet, size as usize, true, 0) {
                self.stats.fec_samples += size;
                self.next = Some(ts);
                continue;
            }
            // Conceal up to where the FEC starts (or the packet, without it).
            let until = if fec_from > next { fec_from } else { ts };
            self.conceal(n);
            self.next = Some((next + n as u64).min(until));
        }
    }

    /// Decodes `packet` (its FEC when `fec`) and queues it from sample
    /// `skip` on, crossfading out of concealment when that played last.
    fn play(&mut self, packet: &[u8], size: usize, fec: bool, skip: usize) -> bool {
        let ch = self.channels;
        let tail = if self.expanding {
            // Where concealment would have gone next, to fade out of.
            self.plc(PLC_STEP);
            self.scratch[..PLC_STEP * ch].to_vec()
        } else {
            Vec::new()
        };
        let n = self
            .decoder
            .decode(packet, &mut self.scratch[..size * ch], fec);
        if n <= skip {
            return false;
        }
        let fade = (tail.len() / ch).min(n - skip);
        for i in 0..fade {
            let w = (i + 1) as f64 / (fade + 1) as f64;
            for c in 0..ch {
                let at = (skip + i) * ch + c;
                let mixed =
                    f64::from(tail[i * ch + c]) * (1.0 - w) + f64::from(self.scratch[at]) * w;
                self.scratch[at] = mixed.round() as i16;
            }
        }
        self.emit(skip, n);
        self.expanding = false;
        self.concealed_run = 0;
        true
    }

    /// Queues `samples` per channel of concealment.
    fn conceal(&mut self, samples: usize) {
        self.plc(samples);
        self.emit(0, samples);
        self.stats.concealed_samples += samples as u64;
        self.expanding = true;
    }

    /// `samples` per channel of Opus packet loss concealment into `scratch`.
    fn plc(&mut self, samples: usize) {
        let out = &mut self.scratch[..samples * self.channels];
        if self.decoder.decode(&[], out, false) == 0 {
            out.fill(0);
        }
    }

    /// Queues `scratch` from sample `from` to `to` (per channel).
    fn emit(&mut self, from: usize, to: usize) {
        self.decoded
            .extend(&self.scratch[from * self.channels..to * self.channels]);
    }
}

#[cfg(test)]
fn rms<'a>(samples: impl Iterator<Item = &'a i16>) -> f64 {
    let (sum, count) = samples.fold((0.0, 0usize), |(s, c), x| {
        (s + f64::from(*x).powi(2), c + 1)
    });
    if count == 0 {
        0.0
    } else {
        (sum / count as f64).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{PACKET, VoiceEncoder};
    use std::time::Duration;

    /// 20 ms Opus packets of a steady tone at `amplitude`, with RTP times.
    fn packets(count: usize, base: u64, amplitude: f32) -> Vec<(u64, Vec<u8>)> {
        let mut encoder = VoiceEncoder::new(32_000, false).unwrap();
        let mut out = Vec::new();
        let mut ts = base;
        for i in 0..count * 2 {
            let frame: Vec<i16> = (0..FRAME)
                .map(|n| {
                    let t = (i * FRAME + n) as f32 / RATE as f32;
                    (amplitude * (2.0 * std::f32::consts::PI * 300.0 * t).sin()) as i16
                })
                .collect();
            if let Some(packet) = encoder.push(&frame).unwrap() {
                out.push((ts, packet));
                ts += PACKET as u64;
            }
        }
        out
    }

    /// Plays `schedule` (arrival in ms per 20 ms packet; `None` = lost)
    /// through the buffer on a simulated 10 ms playout clock that stops as
    /// the last arrival is due to play, so the stream's end is not loss.
    fn run(schedule: &[Option<u64>], amplitude: f32) -> (JitterStats, Vec<i16>) {
        let start = Instant::now();
        let stream = packets(schedule.len(), 1_000_000, amplitude);
        let mut jb = JitterBuffer::new(1).unwrap();
        jb.epoch = start;
        let mut arrivals: Vec<(u64, usize)> = schedule
            .iter()
            .enumerate()
            .filter_map(|(i, at)| at.map(|at| (at, i)))
            .collect();
        arrivals.sort();
        let end = arrivals.last().map_or(0, |a| a.0) + 20;
        let mut played = Vec::new();
        let mut next_arrival = 0;
        for now_ms in (0..=end).step_by(10) {
            while next_arrival < arrivals.len() && arrivals[next_arrival].0 <= now_ms {
                let (at, i) = arrivals[next_arrival];
                let (ts, packet) = &stream[i];
                jb.push(*ts, start + Duration::from_millis(at), packet);
                next_arrival += 1;
            }
            played.extend(jb.pull_at(start + Duration::from_millis(now_ms)));
        }
        (jb.stats(), played)
    }

    #[test]
    fn steady_stream_plays_without_concealment_at_minimum_delay() {
        let schedule: Vec<Option<u64>> = (0..200).map(|i| Some(i * 20)).collect();
        let (stats, _) = run(&schedule, 8_000.0);
        assert_eq!(stats.concealed_samples, 0);
        assert_eq!(stats.stretched_ms, 0);
        assert_eq!(stats.accelerated_ms, 0);
        assert_eq!(stats.fec_samples, 0);
        assert_eq!(stats.rebuffers, 0);
        assert_eq!(stats.late, 0);
        assert_eq!(stats.target_ms, MIN_TARGET_MS);
    }

    #[test]
    fn one_lost_packet_is_rebuilt_from_the_next_packets_fec() {
        let schedule: Vec<Option<u64>> = (0..100).map(|i| (i != 50).then_some(i * 20)).collect();
        let (stats, played) = run(&schedule, 8_000.0);
        assert_eq!(stats.fec_samples, PACKET as u64, "{stats:?}");
        assert_eq!(stats.concealed_samples, 0, "{stats:?}");
        // The tone carries on through packet 50's slot instead of dropping
        // out. (libopus's first normal decode after FEC dips on a pure tone,
        // so only the rebuilt slot itself is checked.)
        let first = played.iter().position(|&s| s != 0).unwrap();
        let slot = &played[first + 50 * PACKET..first + 51 * PACKET];
        assert!(rms(slot.iter()) > 2_000.0, "{}", rms(slot.iter()));
    }

    #[test]
    fn a_burst_loss_is_concealed_then_resumes() {
        let schedule: Vec<Option<u64>> = (0..100)
            .map(|i| (!(40..43).contains(&i)).then_some(i * 20))
            .collect();
        let (stats, _) = run(&schedule, 8_000.0);
        // 40 and 41 are concealed and 42 comes back from 43's FEC.
        // Nothing stretches: the timeline stays intact.
        assert_eq!(stats.concealed_samples, 2 * PACKET as u64, "{stats:?}");
        assert_eq!(stats.stretched_ms, 0, "{stats:?}");
        assert_eq!(stats.fec_samples, PACKET as u64, "{stats:?}");
        assert_eq!(stats.rebuffers, 0, "{stats:?}");
        assert_eq!(stats.late, 0, "{stats:?}");
    }

    #[test]
    fn repeated_lateness_grows_the_delay_until_packets_arrive_in_time() {
        // Every fifth packet 70 ms late, far beyond the starting delay: the
        // packets behind it overtake it and FEC rebuilds it. Once that has
        // happened `LATE_TO_GROW` times the delay grows to the target, and
        // the rest of the 300 play in time.
        let jittery: Vec<Option<u64>> = (0..300)
            .map(|i| Some(i * 20 + if i % 5 == 1 { 70 } else { 0 }))
            .collect();
        let (stats, _) = run(&jittery, 8_000.0);
        assert!(stats.target_ms >= 70, "{stats:?}");
        assert!(stats.late <= LATE_TO_GROW as u64, "{stats:?}");
        assert!(stats.stretched_ms > 0, "{stats:?}");
        assert_eq!(stats.rebuffers, 0, "{stats:?}");
        // Loud speech is never dropped to shorten the delay.
        assert_eq!(stats.accelerated_ms, 0, "{stats:?}");
    }

    #[test]
    fn calm_traffic_after_jitter_sheds_the_extra_delay_in_quiet_frames() {
        // 70 ms late packets build up delay; then a calm, quiet stretch
        // lets the window forget and acceleration drop the excess.
        let mut schedule: Vec<Option<u64>> = (0..150)
            .map(|i| Some(i * 20 + if i % 5 == 1 { 70 } else { 0 }))
            .collect();
        schedule.extend((150..400).map(|i| Some(i * 20)));
        let (stats, _) = run(&schedule, 100.0);
        // Growing starts after `LATE_TO_GROW` late packets, give or take one
        // already on its way.
        assert!(stats.late <= LATE_TO_GROW as u64 + 1, "{stats:?}");
        assert_eq!(stats.target_ms, MIN_TARGET_MS, "{stats:?}");
        assert!(stats.accelerated_ms > 0, "{stats:?}");
        assert!(stats.level_ms <= MIN_TARGET_MS + 60, "{stats:?}");
    }

    #[test]
    fn a_silent_gap_rebuffers_and_late_packets_are_dropped() {
        // Sender stops (DTX) for a second, then resumes with later timestamps.
        let schedule: Vec<Option<u64>> = (0..100)
            .map(|i| {
                if (30..80).contains(&i) {
                    None
                } else {
                    Some(i * 20)
                }
            })
            .collect();
        let (stats, _) = run(&schedule, 8_000.0);
        assert_eq!(stats.rebuffers, 1, "{stats:?}");
        assert!(
            stats.concealed_samples <= (MAX_CONCEAL_MS + 10) * MS,
            "{stats:?}"
        );

        let mut jb = JitterBuffer::new(1).unwrap();
        let stream = packets(10, 0, 8_000.0);
        let now = Instant::now();
        for (ts, p) in &stream[2..] {
            jb.push(*ts, now, p);
        }
        for _ in 0..10 {
            jb.pull();
        }
        jb.push(stream[0].0, now, &stream[0].1);
        assert_eq!(jb.stats().late, 1);
    }
}
