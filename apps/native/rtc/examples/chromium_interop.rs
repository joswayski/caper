//! Interop with real libwebrtc: caper-rtc offers one send-and-receive Opus
//! track to headless Chromium, as a native client offers to the Cloudflare
//! SFU. Both sides send the same WAV; each records what it plays, so the
//! two receive paths (caper-rtc's jitter buffer, libwebrtc's NetEq) can be
//! scored against it under the same simulated loss in both directions.
//!
//! cargo run -p caper-rtc --example chromium_interop -- <chrome> <in.wav> <out-prefix> [seconds] [loss%]
//!
//! Writes <out-prefix>-caper.wav and <out-prefix>-chromium.wav.
//! A local mock: no Cloudflare, no TURN, no network between the peers.

use caper_rtc::audio::{FRAME, VoiceEncoder};
use caper_rtc::jitter::JitterBuffer;
use caper_rtc::peer::{Peer, PeerConfig, PeerEvent};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime};

#[path = "support/wav.rs"]
mod wav;

const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>caper-rtc interop</title>
<script type=module>
const post = (path, body) => fetch(path, {method: 'POST', body});
try {
  const offer = await (await fetch('/offer')).text();
  const pc = new RTCPeerConnection();
  const mic = await navigator.mediaDevices.getUserMedia({audio: {
    echoCancellation: false, noiseSuppression: false, autoGainControl: false}});
  let heard = null;
  const chunks = [];
  pc.ontrack = e => {
    const stream = new MediaStream([e.track]);
    // Chromium only feeds remote audio to WebAudio while an element plays it.
    heard = new Audio(); heard.srcObject = stream; heard.muted = true; heard.play();
    const ctx = new AudioContext({sampleRate: 48000});
    const node = ctx.createScriptProcessor(4096, 1, 1);
    node.onaudioprocess = ev => chunks.push(new Float32Array(ev.inputBuffer.getChannelData(0)));
    ctx.createMediaStreamSource(stream).connect(node);
    node.connect(ctx.destination);
    ctx.resume();
  };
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
  const pcm = new Int16Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) for (const v of c) pcm[at++] = Math.max(-32768, Math.min(32767, v * 32768));
  await post('/pcm', pcm.buffer);
  await post('/report', JSON.stringify(report));
} catch (e) { await post('/report', JSON.stringify({error: String(e)})); }
</script>"#;

fn request(stream: &mut TcpStream) -> (String, Vec<u8>) {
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
    (path, body)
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
    let (chrome, input, prefix) = (&args[1], &args[2], &args[3]);
    let seconds: u64 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(12);
    let loss: u8 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
    let speech = wav::read_wav(input);
    str0m::crypto::from_feature_flags().install_process_default();

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut browser = Command::new(chrome)
        .args([
            "--headless=new",
            "--no-sandbox",
            "--use-fake-ui-for-media-stream",
            "--use-fake-device-for-media-stream",
            &format!("--use-file-for-fake-audio-capture={input}"),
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
        simulated_loss_percent: loss,
        ..PeerConfig::default()
    })
    .unwrap();
    let events = peer.events();
    let (offer, mids) = peer
        .create_offer(&[(MediaKind::Audio, Direction::SendRecv)])
        .unwrap();
    let mid = mids[0];

    let (report_tx, report_rx) = channel();
    let (pcm_tx, pcm_rx) = channel::<Vec<u8>>();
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
                    let answer = String::from_utf8(body).unwrap();
                    server_peer
                        .accept_answer(&answer)
                        .expect("Chromium's answer");
                    respond(&mut stream, "text/plain", "");
                }
                "/pcm" => {
                    respond(&mut stream, "text/plain", "");
                    let _ = pcm_tx.send(body);
                }
                "/report" => {
                    respond(&mut stream, "text/plain", "");
                    let _ = report_tx.send(String::from_utf8_lossy(&body).into_owned());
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
    encoder.set_expected_loss(i32::from(loss));
    let mut jitter = JitterBuffer::new(1).unwrap();
    let mut played: Vec<i16> = Vec::new();
    let mut rtp = 0u64;
    let start = Instant::now();
    let steps = seconds * 100;
    for step in 0..steps {
        let at = step as usize * FRAME;
        let frame: Vec<i16> = (at..at + FRAME)
            .map(|i| speech.get(i).copied().unwrap_or(0))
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

    wav::write_wav(&format!("{prefix}-caper.wav"), &played);
    println!(
        "caper-rtc: connected after {:?}; jitter {:?}; peer {:?}",
        connected_at.saturating_duration_since(start),
        jitter.stats(),
        peer.stats()
    );
    if let Ok(bytes) = pcm_rx.recv_timeout(Duration::from_secs(seconds + 20)) {
        let pcm: Vec<i16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        wav::write_wav(&format!("{prefix}-chromium.wav"), &pcm);
    }
    let report = report_rx
        .recv_timeout(Duration::from_secs(seconds + 20))
        .unwrap_or_else(|_| "{\"error\":\"no report\"}".into());
    println!("chromium: {report}");
    let _ = browser.kill();
    let _ = browser.wait();
}
