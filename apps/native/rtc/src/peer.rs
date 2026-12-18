//! One WebRTC connection to the Cloudflare SFU: str0m's session driven over a
//! real UDP socket, with TURN relays (UDP and TCP to the server) as extra
//! local candidates. Offers and answers are complete (non-trickle): every
//! candidate is gathered before the SDP is made, as Caper's call contract
//! expects.
//!
//! A driver thread blocks on the socket and wakes for str0m's timers; the
//! app's calls (SDP, writes) take the same lock and flush what they produce
//! straight away, so sending never waits for the driver.

use crate::turn::{StreamFramer, Transport, TurnClient, TurnEvent};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use str0m::bwe::Bitrate;
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};

/// The longest the driver sleeps without a reason. Only a backstop: every
/// timer str0m or a relay asks for wakes it, and an app call that moves the
/// next timer earlier wakes it with an empty datagram.
const MAX_SLEEP: Duration = Duration::from_secs(1);
/// Timers due within `INLINE_SLACK` that one `drive` handles in place
/// instead of leaving them to the driver thread. str0m packetizes a written
/// frame on its next timeout, and its pacer asks for one a microsecond after
/// each send; without this every packet waited for the driver's next wake.
const INLINE_TIMEOUTS: usize = 8;
const INLINE_SLACK: Duration = Duration::from_micros(250);

/// An ICE server as the Caper API returns it (`iceServers` in join and turn).
#[derive(Clone, Debug)]
pub struct IceServer {
    pub urls: Vec<String>,
    pub username: Option<String>,
    pub credential: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PeerConfig {
    pub ice_servers: Vec<IceServer>,
    /// Offer only relayed candidates: the test switch for TURN paths.
    pub relay_only: bool,
    /// Starting estimate for bandwidth estimation; `None` turns BWE off
    /// (audio-only connections need none).
    pub bwe_start: Option<Bitrate>,
    /// The host candidate's address; `None` uses the default route's.
    /// Tests pin loopback here.
    pub host_ip: Option<IpAddr>,
}

#[derive(Debug)]
pub enum PeerEvent {
    /// ICE and DTLS are up; media flows.
    Connected,
    /// ICE lost the path (may recover, as libwebrtc's `disconnected`).
    Disconnected,
    /// Unrecoverable: the session closed.
    Failed(String),
    /// The SFU added a track in its offer.
    MediaAdded { mid: Mid, kind: MediaKind },
    /// One depacketized frame (one Opus packet, one video frame).
    Media(Media),
    /// The receiver of one of our video tracks wants a keyframe.
    KeyframeRequest(Mid),
    /// Congestion control's current estimate of what we may send.
    Bitrate(Bitrate),
}

#[derive(Debug)]
pub struct Media {
    pub mid: Mid,
    pub pt: Pt,
    pub codec: Codec,
    /// RTP timestamp in the codec's clock.
    pub rtp_time: u64,
    pub first_seq: u64,
    pub last_seq: u64,
    pub arrived: Instant,
    /// False when packets were lost before this frame.
    pub contiguous: bool,
    pub data: Arc<[u8]>,
}

/// Connection facts for diagnostics.
#[derive(Clone, Debug, Default)]
pub struct PeerStats {
    pub connected: bool,
    pub relayed: bool,
    pub rtt: Option<Duration>,
    pub bytes_tx: u64,
    pub bytes_rx: u64,
    pub ingress_loss: Option<f32>,
    /// Loss the remote reports for what we send (RTCP receiver reports,
    /// over the last report interval, the worst of our streams).
    pub egress_loss: Option<f32>,
    /// Round trip from our sender reports to the remote's receiver reports.
    /// `rtt` comes from TWCC feedback and carries the remote's feedback
    /// interval; this one follows the path, so a queue building shows here.
    pub report_rtt: Option<Duration>,
    pub bwe: Option<Bitrate>,
}

enum Link {
    Udp,
    Tcp(TcpStream),
}

struct Relay {
    id: u64,
    /// Restart that opened it; older relays close once a restart lands.
    generation: u64,
    client: TurnClient,
    link: Link,
}

/// Opens one allocation per transport the servers offer (UDP and TCP to
/// the server; `turns:` needs TLS and is not used yet). Port 53 is never used.
fn open_relays(servers: &[IceServer], generation: u64, next_id: &mut u64) -> Vec<Relay> {
    let now = Instant::now();
    let mut relays = Vec::new();
    let mut seen = Vec::new();
    for server in servers {
        let (Some(user), Some(pass)) = (&server.username, &server.credential) else {
            continue;
        };
        for url in &server.urls {
            let Some((scheme, host_name, port, transport)) = parse_url(url) else {
                continue;
            };
            let transport = match (scheme, transport.unwrap_or("udp")) {
                ("turn", "udp") => Transport::Udp,
                ("turn", "tcp") => Transport::Tcp,
                _ => continue,
            };
            if port == 53 || seen.contains(&transport) {
                continue;
            }
            let Some(addr) = resolve(host_name, port) else {
                continue;
            };
            let link = match transport {
                Transport::Udp => Link::Udp,
                Transport::Tcp => {
                    let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
                    else {
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    Link::Tcp(stream)
                }
            };
            let mut client = TurnClient::new(addr, transport, user, pass);
            client.start(now);
            *next_id += 1;
            relays.push(Relay {
                id: *next_id,
                generation,
                client,
                link,
            });
            seen.push(transport);
        }
    }
    relays
}

struct Inner {
    rtc: Rtc,
    socket: UdpSocket,
    host: Option<SocketAddr>,
    relays: Vec<Relay>,
    /// Relays still allocating; gathering ends when this reaches zero.
    gathering: usize,
    pending: Option<SdpPendingOffer>,
    events: Sender<PeerEvent>,
    stats: PeerStats,
    /// Per sending stream: the loss fraction the remote's last receiver
    /// report gave.
    reports: HashMap<Mid, f32>,
    closed: bool,
    generation: u64,
    next_relay: u64,
    /// Our own socket on loopback: an empty datagram here wakes the driver.
    wake: Option<SocketAddr>,
    /// When the driver will wake by itself; `None` while it is awake.
    asleep_until: Option<Instant>,
}

pub struct Peer {
    inner: Arc<(Mutex<Inner>, Condvar)>,
    driver: Option<JoinHandle<()>>,
}

/// The interface address the default route uses. Connecting a UDP socket
/// sends nothing; it only asks the kernel for a route.
fn default_ip() -> Option<IpAddr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect(("192.0.2.1", 9)).ok()?;
    let ip = probe.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// `turn:host:port?transport=udp` (or `turns:`, `stun:`) into its parts.
fn parse_url(url: &str) -> Option<(&str, &str, u16, Option<&str>)> {
    let (scheme, rest) = url.split_once(':')?;
    let (address, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };
    let (host, port) = match address.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (h, p.parse().ok()?),
        _ => (address, if scheme == "turns" { 5349 } else { 3478 }),
    };
    let transport = query.and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("transport=")));
    Some((scheme, host.trim_matches(['[', ']']), port, transport))
}

fn resolve(host: &str, port: u16) -> Option<SocketAddr> {
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    addrs
        .iter()
        .find(|a| a.is_ipv4())
        .or(addrs.first())
        .copied()
}

impl Peer {
    pub fn new(config: PeerConfig) -> std::io::Result<Self> {
        let now = Instant::now();
        let mut builder = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .enable_h264(true)
            .set_stats_interval(Some(Duration::from_secs(1)))
            // Release audio as it arrives. The jitter buffer orders packets
            // by timestamp itself; holding packets behind a lost one (str0m's
            // default) delays them past their playout time.
            .set_reordering_size_audio(0)
            // Receiver reports every second, not every five: the sender
            // tunes FEC and its bitrate to the loss they carry.
            .set_rtcp_report_interval_audio(Duration::from_secs(1));
        if let Some(start) = config.bwe_start {
            builder = builder.enable_bwe(Some(start));
        }
        let mut rtc = builder.build(now);

        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        let port = socket.local_addr()?.port();
        let wake = Some(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port));
        let host = config
            .host_ip
            .or_else(default_ip)
            .map(|ip| SocketAddr::new(ip, port));
        if !config.relay_only
            && let Some(host) = host
            && let Ok(candidate) = Candidate::host(host, "udp")
        {
            rtc.add_local_candidate(candidate);
        }

        let mut next_relay = 0;
        let relays = open_relays(&config.ice_servers, 0, &mut next_relay);

        let (events, _) = channel();
        let inner = Arc::new((
            Mutex::new(Inner {
                rtc,
                socket: socket.try_clone()?,
                host,
                gathering: relays.len(),
                relays,
                pending: None,
                events,
                stats: PeerStats::default(),
                reports: HashMap::new(),
                closed: false,
                generation: 0,
                next_relay,
                wake,
                asleep_until: None,
            }),
            Condvar::new(),
        ));
        {
            let mut guard = inner.0.lock().unwrap();
            spawn_tcp_readers(&inner, &guard)?;
            guard.drive(Instant::now());
        }
        let driver_inner = inner.clone();
        let driver = std::thread::Builder::new()
            .name("caper-rtc".into())
            .spawn(move || drive_loop(driver_inner, socket))?;
        Ok(Self {
            inner,
            driver: Some(driver),
        })
    }

    /// Receives this peer's events. Call once; a later call replaces the
    /// receiver.
    pub fn events(&self) -> Receiver<PeerEvent> {
        let (tx, rx) = channel();
        self.lock().events = tx;
        rx
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.0.lock().unwrap()
    }

    /// Waits until every TURN allocation has answered or `timeout` passes.
    /// Offers made after this carry the relayed candidates.
    pub fn wait_gathered(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut guard = self.lock();
        while guard.gathering > 0 {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            guard = self.inner.1.wait_timeout(guard, left).unwrap().0;
        }
    }

    /// Adds transceivers and returns our offer with their MIDs.
    pub fn create_offer(
        &self,
        media: &[(MediaKind, Direction)],
    ) -> Result<(String, Vec<Mid>), String> {
        let mut guard = self.lock();
        let mut change = guard.rtc.sdp_api();
        let mids = media
            .iter()
            .map(|(kind, dir)| change.add_media(*kind, *dir, None, None, None))
            .collect();
        let (offer, pending) = change.apply().ok_or("nothing to offer")?;
        guard.pending = Some(pending);
        guard.drive(Instant::now());
        Ok((offer.to_sdp_string(), mids))
    }

    /// Stops transceivers (a closed track) and returns the renegotiation offer.
    pub fn stop_media(&self, mids: &[Mid]) -> Result<Option<String>, String> {
        let mut guard = self.lock();
        let mut change = guard.rtc.sdp_api();
        for mid in mids {
            change.stop_media(*mid);
        }
        let Some((offer, pending)) = change.apply() else {
            return Ok(None);
        };
        guard.pending = Some(pending);
        Ok(Some(offer.to_sdp_string()))
    }

    pub fn accept_answer(&self, sdp: &str) -> Result<(), String> {
        let answer = SdpAnswer::from_sdp_string(sdp).map_err(|e| e.to_string())?;
        let mut guard = self.lock();
        let pending = guard
            .pending
            .take()
            .ok_or("no offer is waiting for an answer")?;
        guard
            .rtc
            .sdp_api()
            .accept_answer(pending, answer)
            .map_err(|e| e.to_string())?;
        let now = Instant::now();
        let current = guard.generation;
        for relay in &mut guard.relays {
            if relay.generation < current {
                relay.client.close(now);
            }
        }
        guard.drive(now);
        guard.relays.retain(|r| r.generation == current);
        Ok(())
    }

    /// Answers the SFU's offer (pulled tracks arrive this way).
    pub fn accept_offer(&self, sdp: &str) -> Result<String, String> {
        let offer = SdpOffer::from_sdp_string(sdp).map_err(|e| e.to_string())?;
        let mut guard = self.lock();
        guard.pending = None;
        let answer = guard
            .rtc
            .sdp_api()
            .accept_offer(offer)
            .map_err(|e| e.to_string())?;
        guard.drive(Instant::now());
        Ok(answer.to_sdp_string())
    }

    /// Restarts ICE on fresh TURN credentials and returns the offer. New
    /// allocations join the old ones, which keep carrying media until the
    /// SFU's answer lands (`accept_answer` then closes them).
    pub fn restart_ice(&self, ice_servers: &[IceServer]) -> Result<String, String> {
        {
            let mut guard = self.lock();
            guard.generation += 1;
            let generation = guard.generation;
            let mut next = guard.next_relay;
            let fresh = open_relays(ice_servers, generation, &mut next);
            guard.next_relay = next;
            guard.gathering = fresh.len();
            let first_new = guard.relays.len();
            guard.relays.extend(fresh);
            spawn_tcp_readers_from(&self.inner, &guard, first_new).map_err(|e| e.to_string())?;
            guard.drive(Instant::now());
        }
        self.wait_gathered(Duration::from_secs(3));
        let mut guard = self.lock();
        let mut change = guard.rtc.sdp_api();
        change.ice_restart(true);
        let (offer, pending) = change.apply().ok_or("nothing to restart")?;
        guard.pending = Some(pending);
        guard.drive(Instant::now());
        Ok(offer.to_sdp_string())
    }

    /// The payload type the SFU negotiated for `codec` on `mid`.
    pub fn payload_type(&self, mid: Mid, codec: Codec) -> Option<Pt> {
        let mut guard = self.lock();
        let writer = guard.rtc.writer(mid)?;
        writer
            .payload_params()
            .find(|p| p.spec().codec == codec)
            .map(|p| p.pt())
    }

    /// Sends one encoded frame. `rtp_time` counts in the codec's clock
    /// (48 kHz for Opus, 90 kHz for video).
    pub fn write(
        &self,
        mid: Mid,
        pt: Pt,
        rtp_time: MediaTime,
        data: &[u8],
        voice: Option<(i8, bool)>,
    ) -> Result<(), String> {
        let mut guard = self.lock();
        let now = Instant::now();
        let mut writer = guard.rtc.writer(mid).ok_or("unknown MID")?;
        if let Some((level, active)) = voice {
            writer = writer.audio_level(level, active);
        }
        writer
            .write(pt, now, rtp_time, data.to_vec())
            .map_err(|e| e.to_string())?;
        guard.drive(now);
        Ok(())
    }

    /// Forgets the offer waiting for an answer: the media it added never
    /// existed (str0m changes nothing until the answer lands).
    pub fn rollback(&self) {
        self.lock().pending = None;
    }

    /// Stops sending on `mids` without renegotiating (the SFU closed them
    /// already). Later offers list them inactive.
    pub fn retire(&self, mids: &[Mid]) {
        let mut guard = self.lock();
        let mut change = guard.rtc.sdp_api();
        for mid in mids {
            change.set_direction(*mid, Direction::Inactive);
        }
    }

    /// What we would like to send (a share's cap), so the bandwidth
    /// estimator probes up to it instead of settling where audio sits.
    pub fn set_desired_bitrate(&self, desired: Bitrate) {
        let mut guard = self.lock();
        guard.rtc.bwe().set_bitrate(Bitrate::ZERO, desired);
        guard.drive(Instant::now());
    }

    pub fn request_keyframe(&self, mid: Mid) {
        let mut guard = self.lock();
        if let Some(mut writer) = guard.rtc.writer(mid) {
            let _ = writer.request_keyframe(None, KeyframeRequestKind::Pli);
        }
        guard.drive(Instant::now());
    }

    /// The host candidate's address, when there is one.
    pub fn local_host(&self) -> Option<SocketAddr> {
        self.lock().host
    }

    pub fn stats(&self) -> PeerStats {
        self.lock().stats.clone()
    }

    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        {
            let mut guard = self.lock();
            if !guard.closed {
                let now = Instant::now();
                guard.rtc.disconnect();
                for relay in &mut guard.relays {
                    relay.client.close(now);
                }
                guard.drive(now);
                guard.closed = true;
                guard.wake_driver();
            }
        }
        if let Some(driver) = self.driver.take() {
            let _ = driver.join();
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Inner {
    /// Drains str0m and the relays: sends what they produced, emits events,
    /// and returns when the next timer is due.
    fn drive(&mut self, now: Instant) -> Instant {
        let mut next = now + MAX_SLEEP;
        let mut inline = 0;
        loop {
            self.flush_relays(now);
            if self.closed {
                return next;
            }
            match self.rtc.poll_output() {
                Ok(Output::Timeout(at)) if at <= now + INLINE_SLACK && inline < INLINE_TIMEOUTS => {
                    inline += 1;
                    let _ = self
                        .rtc
                        .handle_input(Input::Timeout(Instant::now().max(at)));
                }
                Ok(Output::Timeout(at)) => {
                    next = next.min(at);
                    break;
                }
                Ok(Output::Transmit(t)) => self.transmit(t.source, t.destination, &t.contents, now),
                Ok(Output::Event(event)) => self.on_event(event),
                Err(error) => {
                    let _ = self.events.send(PeerEvent::Failed(error.to_string()));
                    self.closed = true;
                    break;
                }
            }
        }
        for relay in &self.relays {
            if let Some(at) = relay.client.poll_timeout() {
                next = next.min(at);
            }
        }
        if self.asleep_until.is_some_and(|until| next < until) {
            self.wake_driver();
        }
        next
    }

    /// Wakes the driver thread from its sleep in `recv_from`.
    fn wake_driver(&mut self) {
        if let Some(wake) = self.wake {
            let _ = self.socket.send_to(&[], wake);
            self.asleep_until = None;
        }
    }

    fn transmit(&mut self, source: SocketAddr, destination: SocketAddr, data: &[u8], now: Instant) {
        if let Some(relay) = self
            .relays
            .iter_mut()
            .find(|r| r.client.relayed() == Some(source))
        {
            relay.client.send_to(destination, data, now);
            self.flush_relays(now);
        } else {
            let _ = self.socket.send_to(data, destination);
        }
    }

    fn flush_relays(&mut self, now: Instant) {
        let mut allocated = Vec::new();
        let mut inbound = Vec::new();
        for relay in &mut self.relays {
            while let Some(bytes) = relay.client.poll_transmit() {
                match &mut relay.link {
                    Link::Udp => {
                        let _ = self.socket.send_to(&bytes, relay.client.server);
                    }
                    Link::Tcp(stream) => {
                        let _ = stream.write_all(&bytes);
                    }
                }
            }
            while let Some(event) = relay.client.poll_event() {
                match event {
                    TurnEvent::Allocated { relayed, .. } => allocated.push(relayed),
                    TurnEvent::Failed(reason) => {
                        tracing::debug!(%reason, "TURN allocation failed");
                        if relay.client.relayed().is_none() {
                            self.gathering = self.gathering.saturating_sub(1);
                        }
                    }
                    TurnEvent::Data { peer, data } => {
                        if let Some(relayed) = relay.client.relayed() {
                            inbound.push((peer, relayed, data));
                        }
                    }
                }
            }
        }
        for relayed in allocated {
            self.gathering = self.gathering.saturating_sub(1);
            let local = self
                .host
                .unwrap_or_else(|| SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0));
            if let Ok(candidate) = Candidate::relayed(relayed, local, "udp") {
                self.rtc.add_local_candidate(candidate);
            }
        }
        for (peer, relayed, data) in inbound {
            self.receive(peer, relayed, &data, now);
        }
    }

    fn receive(&mut self, source: SocketAddr, destination: SocketAddr, data: &[u8], now: Instant) {
        let Ok(receive) = Receive::new(Protocol::Udp, source, destination, data) else {
            return;
        };
        if let Err(error) = self.rtc.handle_input(Input::Receive(now, receive)) {
            tracing::debug!(%error, "rejected datagram");
        }
    }

    fn on_datagram(&mut self, source: SocketAddr, data: &[u8], now: Instant) {
        if let Some(relay) = self
            .relays
            .iter_mut()
            .find(|r| matches!(r.link, Link::Udp) && r.client.server == source)
        {
            relay.client.handle_input(data, now);
        } else if let Some(host) = self.host {
            self.receive(source, host, data, now);
        }
    }

    fn on_event(&mut self, event: Event) {
        tracing::trace!(host = ?self.host, ?event, "str0m event");
        let send = |e| {
            let _ = self.events.send(e);
        };
        match event {
            Event::Connected => {
                self.stats.connected = true;
                send(PeerEvent::Connected);
            }
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                self.stats.connected = false;
                send(PeerEvent::Disconnected);
            }
            Event::MediaAdded(added) => send(PeerEvent::MediaAdded {
                mid: added.mid,
                kind: added.kind,
            }),
            Event::MediaData(data) => send(PeerEvent::Media(Media {
                mid: data.mid,
                pt: data.pt,
                codec: data.params.spec().codec,
                rtp_time: data.time.numer(),
                first_seq: **data.seq_range.start(),
                last_seq: **data.seq_range.end(),
                arrived: data.network_time,
                contiguous: data.contiguous,
                data: data.data,
            })),
            Event::KeyframeRequest(request) => send(PeerEvent::KeyframeRequest(request.mid)),
            Event::EgressBitrateEstimate(str0m::bwe::BweKind::Twcc { estimate, .. }) => {
                self.stats.bwe = Some(estimate);
                send(PeerEvent::Bitrate(estimate));
            }
            Event::MediaEgressStats(stats) => {
                if stats.rtt.is_some() {
                    self.stats.report_rtt = stats.rtt;
                }
                // str0m's own egress loss comes from TWCC over one second and
                // reads far below the real loss; the receiver reports count it,
                // each since the one before.
                if let Some(loss) = stats.loss {
                    self.reports.insert(stats.mid, loss);
                    self.stats.egress_loss = self.reports.values().copied().reduce(f32::max);
                }
            }
            Event::PeerStats(stats) => {
                self.stats.rtt = stats.rtt;
                self.stats.bytes_rx = stats.peer_bytes_rx;
                self.stats.bytes_tx = stats.peer_bytes_tx;
                self.stats.ingress_loss = stats.ingress_loss_fraction;
                if let Some(pair) = stats.selected_candidate_pair {
                    let local = pair.local.addr;
                    self.stats.relayed = self
                        .relays
                        .iter()
                        .any(|r| r.client.relayed() == Some(local));
                }
            }
            _ => {}
        }
    }
}

fn drive_loop(inner: Arc<(Mutex<Inner>, Condvar)>, socket: UdpSocket) {
    let mut buf = vec![0u8; 2048];
    let mut deadline = Instant::now();
    loop {
        let now = Instant::now();
        let wait = deadline
            .saturating_duration_since(now)
            .clamp(Duration::from_millis(1), MAX_SLEEP);
        let _ = socket.set_read_timeout(Some(wait));
        let received = socket.recv_from(&mut buf);
        let now = Instant::now();
        let mut guard = inner.0.lock().unwrap();
        if guard.closed {
            return;
        }
        guard.asleep_until = None;
        let gathering = guard.gathering;
        match received {
            // A wake-up from `wake_driver`.
            Ok((0, _)) => {}
            Ok((n, source)) => guard.on_datagram(source, &buf[..n], now),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            // ICMP unreachable on a dead candidate; keep going.
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
            Err(_) => {}
        }
        if now >= deadline {
            let _ = guard.rtc.handle_input(Input::Timeout(now));
            for relay in &mut guard.relays {
                relay.client.handle_timeout(now);
            }
        }
        deadline = guard.drive(now);
        guard.asleep_until = Some(deadline);
        if guard.gathering != gathering {
            inner.1.notify_all();
        }
    }
}

fn spawn_tcp_readers(inner: &Arc<(Mutex<Inner>, Condvar)>, guard: &Inner) -> std::io::Result<()> {
    spawn_tcp_readers_from(inner, guard, 0)
}

fn spawn_tcp_readers_from(
    inner: &Arc<(Mutex<Inner>, Condvar)>,
    guard: &Inner,
    first: usize,
) -> std::io::Result<()> {
    for relay in &guard.relays[first..] {
        if let Link::Tcp(stream) = &relay.link {
            spawn_tcp_reader(inner.clone(), stream.try_clone()?, relay.id);
        }
    }
    Ok(())
}

fn spawn_tcp_reader(inner: Arc<(Mutex<Inner>, Condvar)>, mut stream: TcpStream, id: u64) {
    let _ = std::thread::Builder::new()
        .name("caper-rtc-turn".into())
        .spawn(move || {
            let mut framer = StreamFramer::default();
            let mut buf = vec![0u8; 4096];
            loop {
                let n = match stream.read(&mut buf) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => n,
                };
                framer.push(&buf[..n]);
                let now = Instant::now();
                let mut guard = inner.0.lock().unwrap();
                if guard.closed {
                    return;
                }
                let Some(index) = guard.relays.iter().position(|r| r.id == id) else {
                    return;
                };
                let gathering = guard.gathering;
                while let Some(frame) = framer.next_frame() {
                    guard.relays[index].client.handle_input(&frame, now);
                }
                guard.drive(now);
                if guard.gathering != gathering {
                    inner.1.notify_all();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cloudflare_ice_urls() {
        assert_eq!(
            parse_url("turn:turn.cloudflare.com:3478?transport=udp"),
            Some(("turn", "turn.cloudflare.com", 3478, Some("udp")))
        );
        assert_eq!(
            parse_url("turns:turn.cloudflare.com:443?transport=tcp"),
            Some(("turns", "turn.cloudflare.com", 443, Some("tcp")))
        );
        assert_eq!(
            parse_url("stun:stun.cloudflare.com:3478"),
            Some(("stun", "stun.cloudflare.com", 3478, None))
        );
        assert_eq!(
            parse_url("turn:[2001:db8::1]:3478?transport=tcp"),
            Some(("turn", "2001:db8::1", 3478, Some("tcp")))
        );
    }
}
