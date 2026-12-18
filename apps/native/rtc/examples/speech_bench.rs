//! Speech through caper-rtc end to end: one peer sends a WAV through Opus,
//! the other plays it out of its jitter buffer, both through the userspace
//! network emulator. Writes what the receiver played (from the moment the
//! sender started, so its offset is the mouth-to-ear delay without devices)
//! and prints CPU time per call second.
//!
//! cargo run --release -p caper-rtc --example speech_bench -- <speech.wav> <out.wav> <condition> [seconds]
//!
//! Conditions: clean, loss5, loss10, loss20, loss30, burst, jitter, squeeze.
//! A loopback mock: one machine, no devices. Score the output separately.
//! With `CAPER_TRACE=<file>` it also writes every packet sent and when each
//! arrived, which `jitter_replay` plays back through the jitter buffer alone.

use caper_rtc::audio::{FRAME, VoiceEncoder};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{Peer, PeerConfig, PeerEvent};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime};

#[path = "support/netem.rs"]
mod netem;
#[path = "support/wav.rs"]
mod wav;

/// User plus system CPU time of this process, from /proc.
fn cpu_time() -> Duration {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let fields: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let ticks: u64 = fields.get(11).and_then(|f| f.parse().ok()).unwrap_or(0)
        + fields.get(12).and_then(|f| f.parse().ok()).unwrap_or(0);
    Duration::from_millis(ticks * 10)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let speech = wav::read_wav(&args[1]);
    let condition = netem::Condition::named(&args[3]).expect("unknown condition");
    let seconds: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(12);
    str0m::crypto::from_feature_flags().install_process_default();

    let config = PeerConfig {
        host_ip: Some(Ipv4Addr::LOCALHOST.into()),
        // Send-side estimation, so Opus follows the link as libwebrtc's does.
        bwe_start: Some(str0m::bwe::Bitrate::kbps(300)),
        ..PeerConfig::default()
    };
    let sender = Peer::new(config.clone()).unwrap();
    let receiver = Peer::new(config).unwrap();
    // Media goes one way; its receiver reports return over a clean path.
    let net = netem::Netem::start(condition, netem::Condition::CLEAN);
    let sender_events = sender.events();
    let receiver_events = receiver.events();
    let (offer, mids) = sender
        .create_offer(&[(MediaKind::Audio, Direction::SendOnly)])
        .unwrap();
    let answer = receiver
        .accept_offer(&netem::via(&offer, net.to_b))
        .unwrap();
    sender
        .accept_answer(&netem::via(&answer, net.to_a))
        .unwrap();
    for events in [&sender_events, &receiver_events] {
        loop {
            match events
                .recv_timeout(Duration::from_secs(10))
                .expect("connect")
            {
                PeerEvent::Connected => break,
                PeerEvent::Failed(reason) => panic!("{reason}"),
                _ => {}
            }
        }
    }
    let mid = mids[0];
    let pt = sender.payload_type(mid, Codec::Opus).unwrap();
    let mut encoder = VoiceEncoder::new(32_000, false).unwrap();
    let mut jitter = JitterBuffer::new(1).unwrap();
    let mut played = Vec::new();
    let mut rtp = 0u64;
    let steps = seconds * 100;
    let mut trace = String::new();
    let cpu_start = cpu_time();
    let start = Instant::now();
    for step in 0..steps {
        let at = step as usize * FRAME;
        let frame: Vec<i16> = (at..at + FRAME)
            .map(|i| speech.get(i).copied().unwrap_or(0))
            .collect();
        if let Some(packet) = encoder.push(&frame).unwrap() {
            let time = MediaTime::new(rtp, Frequency::FORTY_EIGHT_KHZ);
            sender.write(mid, pt, time, &packet, None).unwrap();
            trace += &format!("sent {rtp} {}\n", hex(&packet));
            rtp += caper_rtc::audio::packet_samples(&packet).unwrap_or(960) as u64;
        }
        // The receiver's reports tell the encoder how much loss to protect against.
        if step % 100 == 0 {
            let stats = sender.stats();
            if let Some(loss) = stats.egress_loss {
                encoder.report_loss(loss);
            }
            if let Some(rtt) = stats.report_rtt {
                encoder.report_rtt(rtt);
            }
        }
        while let Ok(event) = sender_events.try_recv() {
            if let PeerEvent::Bitrate(estimate) = event {
                encoder.link_bitrate(estimate.as_u64());
            }
        }
        while let Ok(event) = receiver_events.try_recv() {
            if let PeerEvent::Media(media) = event {
                let at = media.arrived.saturating_duration_since(start).as_micros();
                trace += &format!("recv {} {at} {step}\n", media.rtp_time);
                jitter.push(media.rtp_time, media.arrived, &media.data);
            }
        }
        played.extend(jitter.pull());
        std::thread::sleep(
            (start + Duration::from_millis((step + 1) * 10))
                .saturating_duration_since(Instant::now()),
        );
    }
    let cpu = cpu_time() - cpu_start;
    wav::write_wav(&args[2], &played);
    if let Ok(path) = std::env::var("CAPER_TRACE") {
        std::fs::write(path, trace).unwrap();
    }
    let (sent, lost, _, _) = net.stats();
    println!(
        "{}: lost {lost}/{sent}; CPU {:.2}% of one core (both peers, encode, decode); jitter {:?}",
        args[3],
        cpu.as_secs_f64() / start.elapsed().as_secs_f64() * 100.0,
        jitter.stats()
    );
    sender.close();
    receiver.close();
}
