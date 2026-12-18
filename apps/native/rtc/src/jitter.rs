//! An adaptive jitter buffer for one Opus stream: holds packets just long
//! enough to ride out the network's jitter, decodes them in order, and
//! conceals losses (Opus in-band FEC from the next packet when it arrived,
//! Opus PLC when it did not).
//!
//! The playout device pulls 10 ms at a time. The target delay follows the
//! 95th percentile of recent arrival jitter, as libwebrtc's NetEq does.
//! A packet missing when its turn comes is lost: the next packet's FEC
//! rebuilds it when that packet is here (the target keeps one packet in
//! reserve for this), otherwise concealment replaces it, and playout moves
//! on either way. Moving on keeps the timeline intact; a late packet then
//! counts as late and raises the target. A buffer a full packet below its
//! target stretches with one concealed frame per pull; one running long
//! drops quiet 10 ms frames to catch up, and one that stays dry past
//! `MAX_CONCEAL_MS` rebuffers.

use crate::audio::{FRAME, RATE};
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

const MS: u64 = (RATE / 1000) as u64;
const MIN_TARGET_MS: u64 = 20;
const MAX_TARGET_MS: u64 = 250;
/// Packets kept for the jitter estimate: about two seconds of 20 ms packets.
const WINDOW: usize = 100;
/// Concealment before an empty buffer gives up and rebuffers.
const MAX_CONCEAL_MS: u64 = 80;
/// Beyond this the oldest packets go, whatever they hold.
const MAX_BUFFER_MS: u64 = 1_000;
/// A frame below this RMS may be dropped to shorten the delay.
const QUIET_RMS: f64 = 300.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JitterStats {
    pub packets: u64,
    /// Arrived after their time had already been played or concealed.
    pub late: u64,
    /// 10 ms frames rebuilt from the next packet's FEC.
    pub fec_frames: u64,
    /// 10 ms frames made up by packet loss concealment.
    pub concealed_frames: u64,
    /// 10 ms frames dropped to shorten the delay.
    pub accelerated_frames: u64,
    /// 10 ms concealment frames inserted to grow the delay to its target.
    pub stretched_frames: u64,
    /// Times the buffer ran dry and started over.
    pub rebuffers: u64,
    pub target_ms: u64,
    pub level_ms: u64,
}

pub struct JitterBuffer {
    decoder: opus::Decoder,
    channels: usize,
    /// Encoded packets by RTP timestamp.
    packets: BTreeMap<u64, Vec<u8>>,
    /// RTP time of the next sample to decode; `None` while buffering.
    next: Option<u64>,
    decoded: VecDeque<i16>,
    /// Arrival time minus RTP time, in ms, for recent packets.
    transit: VecDeque<i64>,
    epoch: Instant,
    target_ms: u64,
    concealed_run_ms: u64,
    scratch: Vec<i16>,
    stats: JitterStats,
}

impl JitterBuffer {
    pub fn new(channels: usize) -> Result<Self, String> {
        let layout = if channels == 2 {
            opus::Channels::Stereo
        } else {
            opus::Channels::Mono
        };
        Ok(Self {
            decoder: opus::Decoder::new(RATE, layout).map_err(|e| e.to_string())?,
            channels: channels.clamp(1, 2),
            packets: BTreeMap::new(),
            next: None,
            decoded: VecDeque::new(),
            transit: VecDeque::new(),
            epoch: Instant::now(),
            target_ms: 40,
            concealed_run_ms: 0,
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
            return;
        }
        self.packets.insert(rtp_time, packet.to_vec());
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
        self.target_ms = (p95 + 10).clamp(MIN_TARGET_MS, MAX_TARGET_MS);
    }

    fn buffered_span_ms(&self) -> u64 {
        match (
            self.packets.first_key_value(),
            self.packets.last_key_value(),
        ) {
            (Some((first, _)), Some((last, packet))) => {
                let start = self.next.unwrap_or(*first).min(*first);
                let tail = opus::packet::get_nb_samples(packet, RATE).unwrap_or(960) as u64;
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
        let frame = FRAME * self.channels;
        if self.next.is_none() {
            // Hold the target in reserve beyond the frame about to play.
            if self.buffered_span_ms() < self.target_ms + 10 {
                return vec![0; frame];
            }
            self.next = self.packets.first_key_value().map(|(ts, _)| *ts);
        }
        let level = self.level_ms();
        // A packet's worth of hysteresis: one missing tail packet is loss
        // that FEC or concealment covers, not a reason to add delay.
        if level + 20 < self.target_ms && !self.packets.is_empty() {
            // Below target with audio still queued: the jitter estimate rose.
            // Play 10 ms of concealment ahead of the queue so the delay grows
            // before the next late packet, as NetEq's preemptive expand does.
            self.fill(frame);
            self.conceal();
            self.stats.stretched_frames += 1;
        } else if level > self.target_ms + 40 {
            // Running long: drop one quiet frame. Speech is never cut.
            self.fill(frame);
            if self.decoded.len() >= frame && rms(self.decoded.range(..frame)) < QUIET_RMS {
                self.decoded.drain(..frame);
                self.stats.accelerated_frames += 1;
            }
        }
        self.fill(frame);
        if self.decoded.len() < frame {
            // Ran dry beyond what concealment may cover: start over.
            self.stats.rebuffers += 1;
            self.next = None;
            self.decoded.clear();
            self.concealed_run_ms = 0;
            let _ = self.decoder.reset_state();
            return vec![0; frame];
        }
        self.decoded.drain(..frame).collect()
    }

    fn fill(&mut self, frame: usize) {
        while self.decoded.len() < frame {
            let Some(next) = self.next else { return };
            if let Some(packet) = self.packets.remove(&next) {
                let n = self
                    .decoder
                    .decode(&packet, &mut self.scratch, false)
                    .unwrap_or(0);
                self.emit(n);
                self.next = Some(next + n.max(FRAME) as u64);
                self.concealed_run_ms = 0;
                continue;
            }
            let following = self
                .packets
                .range(next..)
                .next()
                .map(|(ts, p)| (*ts, p.clone()));
            let Some((following_ts, packet)) = following else {
                if self.concealed_run_ms >= MAX_CONCEAL_MS {
                    return;
                }
                // Nothing after it either: conceal and move on.
                self.conceal();
                self.stats.concealed_frames += 1;
                self.concealed_run_ms += 10;
                self.next = Some(next + FRAME as u64);
                continue;
            };
            // A later packet is here, so this one is lost. In-band FEC in the
            // packet right after it carries it; otherwise conceal and move on.
            let span = (following_ts - next) as usize;
            let size = opus::packet::get_nb_samples(&packet, RATE).unwrap_or(0);
            if span == size {
                let n = self
                    .decoder
                    .decode(&packet, &mut self.scratch[..span * self.channels], true)
                    .unwrap_or(0);
                if n > 0 {
                    self.emit(n);
                    self.stats.fec_frames += (n / FRAME) as u64;
                    self.next = Some(next + n as u64);
                    continue;
                }
            }
            self.conceal();
            self.stats.concealed_frames += 1;
            self.next = Some(next + FRAME as u64);
        }
    }

    /// 10 ms of Opus packet loss concealment.
    fn conceal(&mut self) {
        let n = self
            .decoder
            .decode(&[], &mut self.scratch[..FRAME * self.channels], false)
            .unwrap_or(0);
        if n == 0 {
            self.scratch[..FRAME * self.channels].fill(0);
        }
        self.emit(FRAME);
    }

    fn emit(&mut self, samples_per_channel: usize) {
        self.decoded
            .extend(&self.scratch[..samples_per_channel * self.channels]);
    }
}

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
    /// through the buffer on a 10 ms playout clock that stops shortly after
    /// the last arrival, so the stream's end is not counted as loss.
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
        let end = arrivals.last().map_or(0, |a| a.0) + 30;
        let mut played = Vec::new();
        let mut next_arrival = 0;
        for now_ms in (0..=end).step_by(10) {
            while next_arrival < arrivals.len() && arrivals[next_arrival].0 <= now_ms {
                let (at, i) = arrivals[next_arrival];
                let (ts, packet) = &stream[i];
                jb.push(*ts, start + Duration::from_millis(at), packet);
                next_arrival += 1;
            }
            played.extend(jb.pull());
        }
        (jb.stats(), played)
    }

    #[test]
    fn steady_stream_plays_without_concealment_at_minimum_delay() {
        let schedule: Vec<Option<u64>> = (0..200).map(|i| Some(i * 20)).collect();
        let (stats, _) = run(&schedule, 8_000.0);
        assert_eq!(stats.concealed_frames, 0);
        assert_eq!(stats.stretched_frames, 0);
        assert_eq!(stats.accelerated_frames, 0);
        assert_eq!(stats.fec_frames, 0);
        assert_eq!(stats.rebuffers, 0);
        assert_eq!(stats.late, 0);
        assert_eq!(stats.target_ms, MIN_TARGET_MS);
    }

    #[test]
    fn one_lost_packet_is_rebuilt_from_the_next_packets_fec() {
        let schedule: Vec<Option<u64>> = (0..100).map(|i| (i != 50).then_some(i * 20)).collect();
        let (stats, played) = run(&schedule, 8_000.0);
        assert_eq!(stats.fec_frames, 2, "{stats:?}");
        assert_eq!(stats.concealed_frames, 0, "{stats:?}");
        // Playout starts at 20 ms with packet 0, so packet 50 plays from
        // 1020 ms. The tone carries on through it instead of dropping out.
        let gap = &played[1020 * 48..1040 * 48];
        assert!(rms(gap.iter()) > 2_000.0);
    }

    #[test]
    fn a_burst_loss_is_concealed_then_resumes() {
        let schedule: Vec<Option<u64>> = (0..100)
            .map(|i| (!(40..43).contains(&i)).then_some(i * 20))
            .collect();
        let (stats, _) = run(&schedule, 8_000.0);
        // 40 and 41 are concealed (four frames) and 42 comes back from 43's
        // FEC (two frames). Nothing stretches: the timeline stays intact.
        assert_eq!(stats.concealed_frames, 4, "{stats:?}");
        assert_eq!(stats.stretched_frames, 0, "{stats:?}");
        assert_eq!(stats.fec_frames, 2, "{stats:?}");
        assert_eq!(stats.rebuffers, 0, "{stats:?}");
        assert_eq!(stats.late, 0, "{stats:?}");
    }

    #[test]
    fn jitter_beyond_the_starting_delay_costs_one_packet_then_is_covered() {
        // Every fifth packet 70 ms late, more than the 40 ms start: the
        // packets behind it overtake it, so the first one is lost (FEC
        // covers it). The delay then grows and the other 29 play in time.
        let jittery: Vec<Option<u64>> = (0..150)
            .map(|i| Some(i * 20 + if i % 5 == 1 { 70 } else { 0 }))
            .collect();
        let (stats, _) = run(&jittery, 8_000.0);
        assert!(stats.target_ms >= 70, "{stats:?}");
        assert!(stats.late <= 2, "{stats:?}");
        assert!(stats.stretched_frames > 0, "{stats:?}");
        assert_eq!(stats.rebuffers, 0, "{stats:?}");
        // Loud speech is never dropped to shorten the delay.
        assert_eq!(stats.accelerated_frames, 0, "{stats:?}");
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
        assert!(stats.late <= 2, "{stats:?}");
        assert_eq!(stats.target_ms, MIN_TARGET_MS, "{stats:?}");
        assert!(stats.accelerated_frames > 0, "{stats:?}");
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
            stats.concealed_frames * 10 <= MAX_CONCEAL_MS + 10,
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
