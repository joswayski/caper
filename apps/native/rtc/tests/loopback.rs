//! Two caper-rtc peers on this machine: offer/answer, ICE, DTLS-SRTP, then
//! two seconds of Opus through the receiver's jitter buffer. Proves the
//! stack end to end without libwebrtc or a server; Cloudflare interop is
//! checked separately.

use caper_rtc::audio::{FRAME, RATE, VoiceEncoder};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{Peer, PeerConfig, PeerEvent};
use std::net::Ipv4Addr;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, MediaKind, MediaTime};

fn wait_connected(events: &Receiver<PeerEvent>, deadline: Instant) -> Vec<PeerEvent> {
    let mut other = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(PeerEvent::Connected) => return other,
            Ok(PeerEvent::Failed(reason)) => panic!("peer failed: {reason}"),
            Ok(event) => other.push(event),
            Err(_) => panic!("not connected in time"),
        }
    }
}

#[test]
fn two_peers_carry_opus_through_the_jitter_buffer() {
    str0m::crypto::from_feature_flags().install_process_default();
    let config = PeerConfig {
        host_ip: Some(Ipv4Addr::LOCALHOST.into()),
        ..PeerConfig::default()
    };
    let sender = Peer::new(config.clone()).unwrap();
    let receiver = Peer::new(config).unwrap();
    let sender_events = sender.events();
    let receiver_events = receiver.events();

    let (offer, mids) = sender
        .create_offer(&[(MediaKind::Audio, Direction::SendOnly)])
        .unwrap();
    let answer = receiver.accept_offer(&offer).unwrap();
    sender.accept_answer(&answer).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    wait_connected(&sender_events, deadline);
    wait_connected(&receiver_events, deadline);

    let mid = mids[0];
    let pt = sender
        .payload_type(mid, Codec::Opus)
        .expect("Opus negotiated");
    let mut encoder = VoiceEncoder::new(32_000, false).unwrap();
    let mut jitter = JitterBuffer::new(1).unwrap();
    let mut played = Vec::new();
    let mut rtp = 0u64;
    let start = Instant::now();
    // 2 s of a 440 Hz tone, paced in real time, 10 ms per step.
    for step in 0..200u64 {
        let frame: Vec<i16> = (0..FRAME)
            .map(|n| {
                let t = (step as usize * FRAME + n) as f32 / RATE as f32;
                (10_000.0 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()) as i16
            })
            .collect();
        if let Some(packet) = encoder.push(&frame).unwrap() {
            sender
                .write(
                    mid,
                    pt,
                    MediaTime::new(rtp, str0m::media::Frequency::FORTY_EIGHT_KHZ),
                    &packet,
                    None,
                )
                .unwrap();
            rtp += caper_rtc::audio::packet_samples(&packet).unwrap_or(960) as u64;
        }
        while let Ok(event) = receiver_events.try_recv() {
            if let PeerEvent::Media(media) = event {
                jitter.push(media.rtp_time, media.arrived, &media.data);
            }
        }
        played.extend(jitter.pull());
        let next = start + Duration::from_millis((step + 1) * 10);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }

    let stats = jitter.stats();
    assert!(stats.packets >= 95, "{stats:?}");
    assert_eq!(stats.late, 0, "{stats:?}");
    // Once playout starts, the tone plays at its sent level throughout.
    let tail = &played[played.len() - RATE as usize..];
    let rms = (tail.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
    assert!(
        (6_000.0..8_500.0).contains(&rms),
        "received RMS {rms:.0}, sent about 7071"
    );

    let tx = sender.stats();
    assert!(tx.connected && !tx.relayed, "{tx:?}");
    sender.close();
    receiver.close();
}
