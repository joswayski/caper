//! Two caper-rtc peers that may only use relayed candidates, through a real
//! TURN server, once over UDP and once over TCP to the server. Needs a
//! server, so it is ignored by default:
//!
//! CAPER_RTC_TURN=127.0.0.1:3478 CAPER_RTC_TURN_USER=caper CAPER_RTC_TURN_PASS=secret \
//!   cargo test -p caper-rtc --test turn_relay -- --ignored
//!
//! A local coturn proves the TURN client; it is not Cloudflare's TURN or a
//! restrictive network.

use caper_rtc::audio::{FRAME, RATE, VoiceEncoder};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{IceServer, Peer, PeerConfig, PeerEvent};
use std::net::Ipv4Addr;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime};

fn connected(events: &Receiver<PeerEvent>) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(PeerEvent::Connected) => return,
            Ok(PeerEvent::Failed(reason)) => panic!("peer failed: {reason}"),
            Ok(_) => {}
            Err(_) => panic!("not connected through TURN in time"),
        }
    }
}

fn relay_call(transport: &str) {
    let server = std::env::var("CAPER_RTC_TURN").expect("CAPER_RTC_TURN");
    let ice = vec![IceServer {
        urls: vec![format!("turn:{server}?transport={transport}")],
        username: std::env::var("CAPER_RTC_TURN_USER").ok(),
        credential: std::env::var("CAPER_RTC_TURN_PASS").ok(),
    }];
    let config = PeerConfig {
        ice_servers: ice,
        relay_only: true,
        host_ip: Some(Ipv4Addr::LOCALHOST.into()),
        ..PeerConfig::default()
    };
    let sender = Peer::new(config.clone()).unwrap();
    let receiver = Peer::new(config).unwrap();
    let sender_events = sender.events();
    let receiver_events = receiver.events();
    sender.wait_gathered(Duration::from_secs(5));
    receiver.wait_gathered(Duration::from_secs(5));

    let (offer, mids) = sender
        .create_offer(&[(MediaKind::Audio, Direction::SendOnly)])
        .unwrap();
    assert!(
        offer.contains("typ relay"),
        "no relayed candidate: {transport}"
    );
    assert!(
        !offer.contains("typ host"),
        "relay_only offered a host candidate"
    );
    let answer = receiver.accept_offer(&offer).unwrap();
    sender.accept_answer(&answer).unwrap();
    connected(&sender_events);
    connected(&receiver_events);

    let mid = mids[0];
    let pt = sender.payload_type(mid, Codec::Opus).unwrap();
    let mut encoder = VoiceEncoder::new(32_000, false).unwrap();
    let mut jitter = JitterBuffer::new(1).unwrap();
    let mut played = Vec::new();
    let mut rtp = 0;
    let start = Instant::now();
    for step in 0..300u64 {
        let frame: Vec<i16> = (0..FRAME)
            .map(|n| {
                let t = (step as usize * FRAME + n) as f32 / RATE as f32;
                (10_000.0 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()) as i16
            })
            .collect();
        if let Some(packet) = encoder.push(&frame).unwrap() {
            let time = MediaTime::new(rtp, Frequency::FORTY_EIGHT_KHZ);
            sender.write(mid, pt, time, &packet, None).unwrap();
            rtp += caper_rtc::audio::packet_samples(&packet).unwrap_or(960) as u64;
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

    let stats = jitter.stats();
    assert!(stats.packets >= 140, "{transport}: {stats:?}");
    let tail = &played[played.len() - RATE as usize..];
    let rms = (tail.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
    assert!(
        (6_000.0..8_500.0).contains(&rms),
        "{transport}: RMS {rms:.0}"
    );
    let tx = sender.stats();
    let rx = receiver.stats();
    assert!(
        tx.relayed && rx.relayed,
        "{transport}: not relayed {tx:?} {rx:?}"
    );
    println!("{transport}: {stats:?} rtt {:?}", tx.rtt);
}

#[test]
#[ignore = "needs a TURN server (CAPER_RTC_TURN)"]
fn audio_flows_through_turn_over_udp() {
    str0m::crypto::from_feature_flags().install_process_default();
    relay_call("udp");
}

#[test]
#[ignore = "needs a TURN server (CAPER_RTC_TURN)"]
fn audio_flows_through_turn_over_tcp() {
    let _ =
        std::panic::catch_unwind(|| str0m::crypto::from_feature_flags().install_process_default());
    relay_call("tcp");
}
