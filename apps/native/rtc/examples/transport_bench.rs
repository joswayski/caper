//! Transport only, for comparing stacks on the same work: two caper-rtc
//! peers on loopback, one sending a `speech_bench` trace's recorded Opus
//! packets every 20 ms, the other counting what arrives. No codec, no
//! jitter buffer. The same harness exists for Pion and webrtc-rs.
//!
//! cargo run --release -p caper-rtc --example transport_bench -- <trace> [seconds]

use caper_rtc::peer::{Peer, PeerConfig, PeerEvent};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime};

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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let packets: Vec<Vec<u8>> = std::fs::read_to_string(&args[1])
        .unwrap()
        .lines()
        .filter_map(|l| l.strip_prefix("sent "))
        .map(|l| {
            let hex = l.split(' ').nth(1).unwrap();
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect()
        })
        .collect();
    let seconds: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
    str0m::crypto::from_feature_flags().install_process_default();
    let config = PeerConfig {
        host_ip: Some(Ipv4Addr::LOCALHOST.into()),
        ..PeerConfig::default()
    };
    let sender = Peer::new(config.clone()).unwrap();
    let receiver = Peer::new(config).unwrap();
    let (sender_events, receiver_events) = (sender.events(), receiver.events());
    let (offer, mids) = sender
        .create_offer(&[(MediaKind::Audio, Direction::SendOnly)])
        .unwrap();
    let answer = receiver.accept_offer(&offer).unwrap();
    sender.accept_answer(&answer).unwrap();
    for events in [&sender_events, &receiver_events] {
        while !matches!(
            events
                .recv_timeout(Duration::from_secs(10))
                .expect("connect"),
            PeerEvent::Connected
        ) {}
    }
    let pt = sender.payload_type(mids[0], Codec::Opus).unwrap();
    let mut received = 0u64;
    let total = seconds * 50;
    let (start, cpu_start) = (Instant::now(), cpu_time());
    for i in 0..total {
        let time = MediaTime::new(i * 960, Frequency::FORTY_EIGHT_KHZ);
        let packet = &packets[i as usize % packets.len()];
        sender.write(mids[0], pt, time, packet, None).unwrap();
        while sender_events.try_recv().is_ok() {}
        while let Ok(event) = receiver_events.try_recv() {
            received += u64::from(matches!(event, PeerEvent::Media(_)));
        }
        std::thread::sleep(
            (start + Duration::from_millis((i + 1) * 20)).saturating_duration_since(Instant::now()),
        );
    }
    std::thread::sleep(Duration::from_millis(100));
    while let Ok(event) = receiver_events.try_recv() {
        received += u64::from(matches!(event, PeerEvent::Media(_)));
    }
    let cpu = cpu_time() - cpu_start;
    println!(
        "caper-rtc: received {received}/{total}; CPU {:.2}% of one core (both peers, transport only)",
        cpu.as_secs_f64() / start.elapsed().as_secs_f64() * 100.0
    );
    sender.close();
    receiver.close();
}
