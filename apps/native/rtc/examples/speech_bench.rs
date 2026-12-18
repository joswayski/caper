//! Speech through caper-rtc end to end: one peer sends a WAV through Opus,
//! the other plays it out of its jitter buffer, with simulated packet loss.
//! Writes what the receiver played and prints CPU time per call second.
//!
//! cargo run --release -p caper-rtc --example speech_bench -- <speech.wav> <out.wav> <loss%> [seconds]
//!
//! A loopback mock: one machine, no devices, no network between the peers.
//! Score the output against the input with PESQ separately.

use caper_rtc::audio::{FRAME, RATE, VoiceEncoder};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{Peer, PeerConfig, PeerEvent};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime};

/// 16-bit mono PCM from a WAV file's `data` chunk.
fn read_wav(path: &str) -> Vec<i16> {
    let bytes = std::fs::read(path).expect("read WAV");
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        if &bytes[at..at + 4] == b"data" {
            let end = (at + 8 + size).min(bytes.len());
            return bytes[at + 8..end]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
        }
        at += 8 + size + (size & 1);
    }
    panic!("no data chunk");
}

fn write_wav(path: &str, pcm: &[i16]) {
    let data = pcm.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, out).expect("write WAV");
}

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
    let speech = read_wav(&args[1]);
    let loss: u8 = args[3].parse().unwrap();
    let seconds: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(12);
    str0m::crypto::from_feature_flags().install_process_default();

    let host_ip = Some(Ipv4Addr::LOCALHOST.into());
    let sender = Peer::new(PeerConfig {
        host_ip,
        ..PeerConfig::default()
    })
    .unwrap();
    // Loss applies to what the receiver gets (and the reports it sends back).
    let receiver = Peer::new(PeerConfig {
        host_ip,
        simulated_loss_percent: loss,
        ..PeerConfig::default()
    })
    .unwrap();
    let sender_events = sender.events();
    let receiver_events = receiver.events();
    let (offer, mids) = sender
        .create_offer(&[(MediaKind::Audio, Direction::SendOnly)])
        .unwrap();
    sender
        .accept_answer(&receiver.accept_offer(&offer).unwrap())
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
    encoder.set_expected_loss(i32::from(loss));
    let mut jitter = JitterBuffer::new(1).unwrap();
    let mut played = Vec::new();
    let mut rtp = 0u64;
    let steps = seconds * 100;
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
            rtp += 960;
        }
        while let Ok(event) = receiver_events.try_recv() {
            if let PeerEvent::Media(media) = event {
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
    write_wav(&args[2], &played);
    println!(
        "loss {loss}%: CPU {:.2}% of one core (both peers, encode, decode); jitter {:?}",
        cpu.as_secs_f64() / start.elapsed().as_secs_f64() * 100.0,
        jitter.stats()
    );
    sender.close();
    receiver.close();
}
