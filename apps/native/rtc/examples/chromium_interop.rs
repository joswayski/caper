//! Interop with real libwebrtc: caper-rtc offers one send-and-receive Opus
//! track to headless Chromium, as a native client offers to the Cloudflare
//! SFU. Each side sends a tone and measures what it hears from the other.
//!
//! cargo run -p caper-rtc --example chromium_interop -- <chrome> <tone.wav> [seconds]
//!
//! A local mock: no Cloudflare, no TURN, no network between the peers.

use caper_rtc::audio::{FRAME, RATE, VoiceEncoder};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{Peer, PeerConfig, PeerEvent};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime};

const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>caper-rtc interop</title>
<script type=module>
const post = (path, body) => fetch(path, {method: 'POST', body});
try {
  const offer = await (await fetch('/offer')).text();
  const pc = new RTCPeerConnection();
  const mic = await navigator.mediaDevices.getUserMedia({audio: {
    echoCancellation: false, noiseSuppression: false, autoGainControl: false}});
  let heard = null;
  pc.ontrack = e => { heard = new Audio(); heard.srcObject = new MediaStream([e.track]); heard.play(); };
  await pc.setRemoteDescription({type: 'offer', sdp: offer});
  const t = pc.getTransceivers()[0];
  t.direction = 'sendrecv';
  await t.sender.replaceTrack(mic.getAudioTracks()[0]);
  await pc.setLocalDescription(await pc.createAnswer());
  await new Promise(r => pc.iceGatheringState === 'complete' ? r() :
    pc.addEventListener('icegatheringstatechange', () => pc.iceGatheringState === 'complete' && r()));
  await post('/answer', pc.localDescription.sdp);
  const seconds = Number(new URL(location).searchParams.get('s'));
  await new Promise(r => setTimeout(r, seconds * 1000));
  const report = {connection: pc.connectionState};
  (await pc.getStats()).forEach(s => {
    if (s.type === 'inbound-rtp' && s.kind === 'audio') report.inbound = {
      packetsReceived: s.packetsReceived, packetsLost: s.packetsLost, jitter: s.jitter,
      totalSamplesReceived: s.totalSamplesReceived, concealedSamples: s.concealedSamples,
      audioLevel: s.audioLevel, totalAudioEnergy: s.totalAudioEnergy,
      totalSamplesDuration: s.totalSamplesDuration, jitterBufferDelay: s.jitterBufferDelay,
      jitterBufferEmittedCount: s.jitterBufferEmittedCount};
    if (s.type === 'outbound-rtp' && s.kind === 'audio') report.outbound = {
      packetsSent: s.packetsSent, bytesSent: s.bytesSent};
    if (s.type === 'media-source' && s.kind === 'audio') report.source = {
      audioLevel: s.audioLevel, totalAudioEnergy: s.totalAudioEnergy, totalSamplesDuration: s.totalSamplesDuration};
    if (s.type === 'codec') (report.codecs ??= []).push(s.mimeType + ' ' + (s.sdpFmtpLine ?? ''));
  });
  await post('/report', JSON.stringify(report));
} catch (e) { await post('/report', JSON.stringify({error: String(e)})); }
</script>"#;

fn request(stream: &mut TcpStream) -> (String, String) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        if header.trim().is_empty() {
            break;
        }
        if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    (path, String::from_utf8(body).unwrap())
}

fn respond(stream: &mut TcpStream, kind: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (chrome, wav) = (&args[1], &args[2]);
    let seconds: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8);
    str0m::crypto::from_feature_flags().install_process_default();

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut browser = Command::new(chrome)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--use-fake-ui-for-media-stream",
            "--use-fake-device-for-media-stream",
            &format!("--use-file-for-fake-audio-capture={wav}"),
            "--autoplay-policy=no-user-gesture-required",
            "--allow-loopback-in-peer-connection",
            "--disable-features=WebRtcHideLocalIpsWithMdns",
            &format!("http://127.0.0.1:{port}/?s={seconds}"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start Chromium");

    let peer = Peer::new(PeerConfig {
        host_ip: Some(Ipv4Addr::LOCALHOST.into()),
        ..PeerConfig::default()
    })
    .unwrap();
    let events = peer.events();
    let (offer, mids) = peer
        .create_offer(&[(MediaKind::Audio, Direction::SendRecv)])
        .unwrap();
    let mid = mids[0];

    let (report_tx, report_rx) = channel();
    let answer_peer = std::sync::Arc::new(peer);
    let server_peer = answer_peer.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (path, body) = request(&mut stream);
            match path.split('?').next().unwrap() {
                "/" => respond(&mut stream, "text/html", PAGE),
                "/offer" => respond(&mut stream, "application/sdp", &offer),
                "/answer" => {
                    server_peer.accept_answer(&body).expect("Chromium's answer");
                    respond(&mut stream, "text/plain", "");
                }
                "/report" => {
                    respond(&mut stream, "text/plain", "");
                    let _ = report_tx.send(body);
                }
                _ => respond(&mut stream, "text/plain", ""),
            }
        }
    });

    let peer = answer_peer;
    let deadline = Instant::now() + Duration::from_secs(20);
    let connected_at = loop {
        match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(PeerEvent::Connected) => break Instant::now(),
            Ok(PeerEvent::Failed(reason)) => panic!("failed: {reason}"),
            Ok(_) => {}
            Err(_) => panic!("Chromium never connected"),
        }
    };
    let pt = peer
        .payload_type(mid, Codec::Opus)
        .expect("Opus negotiated");
    let mut encoder = VoiceEncoder::new(32_000, false).unwrap();
    let mut jitter = JitterBuffer::new(1).unwrap();
    let mut played: Vec<i16> = Vec::new();
    let mut rtp = 0u64;
    let start = Instant::now();
    let steps = seconds * 100;
    for step in 0..steps {
        let frame: Vec<i16> = (0..FRAME)
            .map(|n| {
                let t = (step as usize * FRAME + n) as f32 / RATE as f32;
                (10_000.0 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()) as i16
            })
            .collect();
        if let Some(packet) = encoder.push(&frame).unwrap() {
            let time = MediaTime::new(rtp, Frequency::FORTY_EIGHT_KHZ);
            peer.write(mid, pt, time, &packet, None).unwrap();
            rtp += 960;
        }
        while let Ok(event) = events.try_recv() {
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

    let tail = &played[played.len().saturating_sub(2 * RATE as usize)..];
    let rms =
        (tail.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / tail.len().max(1) as f64).sqrt();
    // Zero crossings give the tone's frequency.
    let crossings = tail.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    let hz = crossings as f64 / 2.0 / (tail.len() as f64 / f64::from(RATE));
    let stats = peer.stats();
    println!(
        "caper-rtc: connected in {:?}, heard Chromium at RMS {rms:.0}, {hz:.0} Hz; jitter {:?}; peer {:?}",
        connected_at.duration_since(start.min(connected_at)),
        jitter.stats(),
        stats
    );
    let report = report_rx
        .recv_timeout(Duration::from_secs(seconds + 20))
        .unwrap_or_else(|_| "{\"error\":\"no report\"}".into());
    println!("chromium: {report}");
    let _ = browser.kill();
    let _ = browser.wait();
}
