//! Two caper-rtc peers on this machine: offer/answer, ICE, DTLS-SRTP, then
//! two seconds of Opus through the receiver's jitter buffer, and a VP8
//! screen share with a keyframe request. Proves the stack end to end without
//! libwebrtc or a server; Cloudflare interop is checked separately.

use caper_rtc::audio::{FRAME, RATE, VoiceEncoder};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{Peer, PeerConfig, PeerEvent};
use caper_rtc::video::{ScreenDecoder, ScreenEncoder, is_keyframe};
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

/// A connected sender and receiver with one send-only `kind` track.
fn connected(
    kind: MediaKind,
) -> (
    Peer,
    Peer,
    Receiver<PeerEvent>,
    Receiver<PeerEvent>,
    str0m::media::Mid,
) {
    str0m::crypto::from_feature_flags().install_process_default();
    let config = PeerConfig {
        host_ip: Some(Ipv4Addr::LOCALHOST.into()),
        ..PeerConfig::default()
    };
    let sender = Peer::new(config.clone()).unwrap();
    let receiver = Peer::new(config).unwrap();
    let sender_events = sender.events();
    let receiver_events = receiver.events();

    let (offer, mids) = sender.create_offer(&[(kind, Direction::SendOnly)]).unwrap();
    let answer = receiver.accept_offer(&offer).unwrap();
    sender.accept_answer(&answer).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    wait_connected(&sender_events, deadline);
    wait_connected(&receiver_events, deadline);
    (sender, receiver, sender_events, receiver_events, mids[0])
}

#[test]
fn two_peers_carry_opus_through_the_jitter_buffer() {
    let (sender, receiver, _, receiver_events, mid) = connected(MediaKind::Audio);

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

#[test]
fn a_vp8_share_arrives_whole_and_a_keyframe_request_reaches_the_sharer() {
    let (sender, receiver, sender_events, receiver_events, mid) = connected(MediaKind::Video);
    let pt = sender
        .payload_type(mid, Codec::Vp8)
        .expect("VP8 negotiated");
    // A 640x360 page of dark text lines on white: its keyframe spans many
    // RTP packets.
    let (w, h) = (640, 360);
    let ink = |x: usize, y: usize, shift: usize| (x / 4 + y / 10 + shift) % 5 < 3;
    let page = |shift: usize| {
        let mut frame = vec![235u8; w * h];
        for y in (16..h - 16).step_by(10) {
            for x in 16..w - 16 {
                if ink(x, y, shift) {
                    frame[y * w + x] = 16;
                    frame[(y + 1) * w + x] = 16;
                }
            }
        }
        frame.extend(vec![128u8; w * h / 2]);
        frame
    };
    let mut encoder = ScreenEncoder::new(1_500_000, 30.0).unwrap();
    let mut decoder = ScreenDecoder::new().unwrap();
    let mut received = Vec::new();
    let mut requested = false;
    let mut bgra = Vec::new();
    let start = Instant::now();
    let steps = 45u64;
    let shift_at = |step: u64| step as usize / 5;
    for step in 0..steps {
        // Every viewer request becomes the next frame's keyframe.
        while let Ok(event) = sender_events.try_recv() {
            if matches!(event, PeerEvent::KeyframeRequest(m) if m == mid) {
                requested = true;
                encoder.request_keyframe();
            }
        }
        let unit = encoder.encode(&page(shift_at(step)), w, h).unwrap();
        if !unit.is_empty() {
            let time = MediaTime::new(step * 3_000, str0m::media::Frequency::NINETY_KHZ);
            sender.write(mid, pt, time, &unit, None).unwrap();
        }
        while let Ok(event) = receiver_events.try_recv() {
            if let PeerEvent::Media(media) = event {
                assert_eq!(media.codec, Codec::Vp8);
                let key = is_keyframe(media.codec, &media.data);
                let size = decoder
                    .decode_bgra(media.codec, &media.data, &mut bgra)
                    .unwrap();
                received.push((key, media.contiguous, size));
            }
        }
        if step == 20 {
            receiver.request_keyframe(mid);
        }
        let next = start + Duration::from_millis((step + 1) * 33);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }

    assert!(received.len() >= 30, "{} frames", received.len());
    assert!(received[0].0, "the share starts with a keyframe");
    assert!(received.iter().all(|(_, contiguous, _)| *contiguous));
    assert!(received.iter().all(|(_, _, size)| *size == Some((w, h))));
    assert!(requested, "the receiver's PLI reached the sharer");
    assert!(
        received[1..].iter().any(|(key, _, _)| *key),
        "a keyframe answered the request"
    );
    // The last picture shows the page: white paper, a dark line.
    assert!(bgra[..3].iter().all(|c| *c > 230), "{:?}", &bgra[..4]);
    // The middle of a run of ink twelve pixels wide on the first line,
    // past the margin.
    let last = shift_at(steps - 1);
    let x = (22..w)
        .find(|&x| ink(x - 6, 16, last) && ink(x + 5, 16, last))
        .unwrap();
    let line = (16 * w + x) * 4;
    assert!(
        bgra[line..line + 3].iter().all(|c| *c < 40),
        "{:?}",
        &bgra[line..line + 4]
    );
    sender.close();
    receiver.close();
}
