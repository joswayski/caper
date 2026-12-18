//! A sans-IO TURN client (RFC 8656) for one allocation: allocate with
//! long-term credentials, keep it refreshed, open permissions and channels to
//! the peers ICE talks to, and wrap and unwrap their datagrams.
//!
//! str0m treats TURN like a network interface: a relayed candidate is an
//! address we own. This module makes that address real.

use crate::stun::{self, Builder, Class, Message, attr};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

const SOFTWARE: &[u8] = b"caper-rtc";
const PERMISSION_REFRESH: Duration = Duration::from_secs(240);
const CHANNEL_REFRESH: Duration = Duration::from_secs(480);
const FIRST_RTO: Duration = Duration::from_millis(500);
const MAX_ATTEMPTS: u32 = 6;
/// Datagrams held for a peer while its permission is being created.
const MAX_QUEUED: usize = 32;

/// How the client reaches the TURN server. TCP and TLS share the stream
/// framing (ChannelData padded to four bytes) and never retransmit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Udp,
    Tcp,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TurnEvent {
    /// The relay is ready: `relayed` is the candidate, `mapped` our address
    /// as the server saw it.
    Allocated {
        relayed: SocketAddr,
        mapped: Option<SocketAddr>,
    },
    /// The allocation could not be made or kept.
    Failed(String),
    /// A peer's datagram arrived through the relay.
    Data { peer: SocketAddr, data: Vec<u8> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    Allocate,
    Refresh,
    Permission(IpAddr),
    Channel(SocketAddr, u16),
}

struct Pending {
    txid: [u8; 12],
    request: Request,
    bytes: Vec<u8>,
    attempts: u32,
    resend_at: Instant,
}

#[derive(Default)]
struct Permission {
    granted: bool,
    in_flight: bool,
    refresh_at: Option<Instant>,
    queued: Vec<(SocketAddr, Vec<u8>)>,
}

struct Channel {
    number: u16,
    bound: bool,
    refresh_at: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    Idle,
    Allocating,
    Allocated,
    Closed,
}

pub struct TurnClient {
    pub server: SocketAddr,
    transport: Transport,
    username: String,
    password: String,
    realm: Option<String>,
    nonce: Option<Vec<u8>>,
    key: Option<[u8; 16]>,
    state: State,
    relayed: Option<SocketAddr>,
    refresh_at: Option<Instant>,
    pending: Vec<Pending>,
    permissions: HashMap<IpAddr, Permission>,
    channels: HashMap<SocketAddr, Channel>,
    channel_peers: HashMap<u16, SocketAddr>,
    next_channel: u16,
    out: VecDeque<Vec<u8>>,
    events: VecDeque<TurnEvent>,
}

fn txid() -> [u8; 12] {
    let mut id = [0u8; 12];
    for chunk in id.chunks_mut(8) {
        let r = fastrand::u64(..).to_be_bytes();
        chunk.copy_from_slice(&r[..chunk.len()]);
    }
    id
}

impl TurnClient {
    pub fn new(server: SocketAddr, transport: Transport, username: &str, password: &str) -> Self {
        Self {
            server,
            transport,
            username: username.to_owned(),
            password: password.to_owned(),
            realm: None,
            nonce: None,
            key: None,
            state: State::Idle,
            relayed: None,
            refresh_at: None,
            pending: Vec::new(),
            permissions: HashMap::new(),
            channels: HashMap::new(),
            channel_peers: HashMap::new(),
            next_channel: 0x4000,
            out: VecDeque::new(),
            events: VecDeque::new(),
        }
    }

    pub fn relayed(&self) -> Option<SocketAddr> {
        self.relayed
    }

    pub fn is_closed(&self) -> bool {
        self.state == State::Closed
    }

    /// Starts the allocation.
    pub fn start(&mut self, now: Instant) {
        if self.state == State::Idle {
            self.state = State::Allocating;
            self.request(Request::Allocate, now);
        }
    }

    /// Releases the allocation (a Refresh with lifetime 0), best effort.
    pub fn close(&mut self, now: Instant) {
        if self.state == State::Allocated {
            let bytes = self.build(Request::Refresh, txid(), Some(0));
            self.out.push_back(bytes);
        }
        let _ = now;
        self.state = State::Closed;
        self.pending.clear();
    }

    /// The next bytes to write to the server.
    pub fn poll_transmit(&mut self) -> Option<Vec<u8>> {
        self.out.pop_front()
    }

    pub fn poll_event(&mut self) -> Option<TurnEvent> {
        self.events.pop_front()
    }

    /// The earliest time `handle_timeout` has work to do.
    pub fn poll_timeout(&self) -> Option<Instant> {
        let mut at = self.refresh_at;
        let mut earliest = |t: Option<Instant>| {
            if let Some(t) = t {
                at = Some(at.map_or(t, |a| a.min(t)));
            }
        };
        if self.transport == Transport::Udp {
            for p in &self.pending {
                earliest(Some(p.resend_at));
            }
        }
        for p in self.permissions.values() {
            earliest(p.refresh_at);
        }
        for c in self.channels.values() {
            earliest(c.refresh_at);
        }
        at
    }

    pub fn handle_timeout(&mut self, now: Instant) {
        if self.state == State::Closed {
            return;
        }
        if self.transport == Transport::Udp {
            let mut failed = None;
            for p in &mut self.pending {
                if p.resend_at <= now {
                    if p.attempts >= MAX_ATTEMPTS {
                        failed = Some(p.request);
                        continue;
                    }
                    p.attempts += 1;
                    p.resend_at = now + FIRST_RTO * 2u32.pow(p.attempts - 1).min(8);
                    self.out.push_back(p.bytes.clone());
                }
            }
            if let Some(request) = failed {
                self.pending.retain(|p| p.request != request);
                self.on_timeout(request);
            }
        }
        if self.refresh_at.is_some_and(|t| t <= now) {
            self.refresh_at = None;
            self.request(Request::Refresh, now);
        }
        let due: Vec<IpAddr> = self
            .permissions
            .iter()
            .filter(|(_, p)| p.refresh_at.is_some_and(|t| t <= now))
            .map(|(ip, _)| *ip)
            .collect();
        for ip in due {
            self.permission(ip, now);
        }
        let due: Vec<(SocketAddr, u16)> = self
            .channels
            .iter()
            .filter(|(_, c)| c.refresh_at.is_some_and(|t| t <= now))
            .map(|(peer, c)| (*peer, c.number))
            .collect();
        for (peer, number) in due {
            if let Some(c) = self.channels.get_mut(&peer) {
                c.refresh_at = None;
            }
            self.request(Request::Channel(peer, number), now);
        }
    }

    fn on_timeout(&mut self, request: Request) {
        match request {
            Request::Allocate | Request::Refresh => self.fail("TURN server did not answer"),
            Request::Permission(ip) => {
                if let Some(p) = self.permissions.get_mut(&ip) {
                    p.in_flight = false;
                    p.queued.clear();
                }
            }
            Request::Channel(peer, _) => {
                if let Some(c) = self.channels.get_mut(&peer) {
                    c.bound = false;
                }
            }
        }
    }

    fn fail(&mut self, reason: &str) {
        if self.state != State::Closed {
            self.state = State::Closed;
            self.pending.clear();
            self.events.push_back(TurnEvent::Failed(reason.to_owned()));
        }
    }

    fn build(&self, request: Request, id: [u8; 12], lifetime: Option<u32>) -> Vec<u8> {
        let method = match request {
            Request::Allocate => stun::ALLOCATE,
            Request::Refresh => stun::REFRESH,
            Request::Permission(_) => stun::CREATE_PERMISSION,
            Request::Channel(..) => stun::CHANNEL_BIND,
        };
        let mut b = Builder::new(method, Class::Request, id);
        b.attr(attr::SOFTWARE, SOFTWARE);
        match request {
            Request::Allocate => {
                // UDP relaying (protocol 17), whatever carries us to the server.
                b.attr(attr::REQUESTED_TRANSPORT, &[17, 0, 0, 0]);
            }
            Request::Refresh => {
                if let Some(lifetime) = lifetime {
                    b.u32(attr::LIFETIME, lifetime);
                }
            }
            Request::Permission(ip) => {
                b.xor_address(attr::XOR_PEER_ADDRESS, SocketAddr::new(ip, 0));
            }
            Request::Channel(peer, number) => {
                b.attr(
                    attr::CHANNEL_NUMBER,
                    &[(number >> 8) as u8, number as u8, 0, 0],
                );
                b.xor_address(attr::XOR_PEER_ADDRESS, peer);
            }
        }
        if let (Some(realm), Some(nonce), Some(key)) = (&self.realm, &self.nonce, &self.key) {
            b.attr(attr::USERNAME, self.username.as_bytes())
                .attr(attr::REALM, realm.as_bytes())
                .attr(attr::NONCE, nonce);
            b.finish(Some(key))
        } else {
            b.finish(None)
        }
    }

    fn request(&mut self, request: Request, now: Instant) {
        self.pending.retain(|p| p.request != request);
        let id = txid();
        let bytes = self.build(request, id, None);
        self.out.push_back(bytes.clone());
        self.pending.push(Pending {
            txid: id,
            request,
            bytes,
            attempts: 1,
            resend_at: now + FIRST_RTO,
        });
    }

    fn permission(&mut self, ip: IpAddr, now: Instant) {
        let p = self.permissions.entry(ip).or_default();
        p.refresh_at = None;
        if !p.in_flight {
            p.in_flight = true;
            self.request(Request::Permission(ip), now);
        }
    }

    /// Wraps a datagram for `peer`: ChannelData once a channel is bound,
    /// otherwise a Send indication. The first datagram to a new peer opens
    /// its permission and channel and waits for the permission.
    pub fn send_to(&mut self, peer: SocketAddr, data: &[u8], now: Instant) {
        if self.state != State::Allocated {
            return;
        }
        if let Some(channel) = self.channels.get(&peer).filter(|c| c.bound) {
            let mut frame = Vec::with_capacity(4 + data.len() + 3);
            frame.extend_from_slice(&channel.number.to_be_bytes());
            frame.extend_from_slice(&(data.len() as u16).to_be_bytes());
            frame.extend_from_slice(data);
            if self.transport == Transport::Tcp {
                while !frame.len().is_multiple_of(4) {
                    frame.push(0);
                }
            }
            self.out.push_back(frame);
            return;
        }
        let granted = self.permissions.get(&peer.ip()).is_some_and(|p| p.granted);
        if !granted {
            self.permission(peer.ip(), now);
            let p = self.permissions.get_mut(&peer.ip()).unwrap();
            if p.queued.len() < MAX_QUEUED {
                p.queued.push((peer, data.to_vec()));
            }
            return;
        }
        if !self.channels.contains_key(&peer) && self.next_channel <= 0x4FFF {
            let number = self.next_channel;
            self.next_channel += 1;
            self.channels.insert(
                peer,
                Channel {
                    number,
                    bound: false,
                    refresh_at: None,
                },
            );
            self.channel_peers.insert(number, peer);
            self.request(Request::Channel(peer, number), now);
        }
        let mut b = Builder::new(stun::SEND, Class::Indication, txid());
        b.xor_address(attr::XOR_PEER_ADDRESS, peer)
            .attr(attr::DATA, data);
        self.out.push_back(b.finish(None));
    }

    /// Handles one datagram (UDP) or one framed message (TCP) from the server.
    pub fn handle_input(&mut self, buf: &[u8], now: Instant) {
        if buf.len() >= 4 && (0x40..0x80).contains(&buf[0]) {
            let number = u16::from_be_bytes([buf[0], buf[1]]);
            let len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
            if let (Some(peer), Some(data)) = (self.channel_peers.get(&number), buf.get(4..4 + len))
            {
                self.events.push_back(TurnEvent::Data {
                    peer: *peer,
                    data: data.to_vec(),
                });
            }
            return;
        }
        let Some(message) = Message::parse(buf) else {
            return;
        };
        if message.class == Class::Indication {
            if message.method == stun::DATA
                && let (Some(peer), Some(data)) = (
                    message.xor_address(attr::XOR_PEER_ADDRESS),
                    message.get(attr::DATA),
                )
            {
                self.events.push_back(TurnEvent::Data {
                    peer,
                    data: data.to_vec(),
                });
            }
            return;
        }
        let Some(index) = self.pending.iter().position(|p| p.txid == message.txid) else {
            return;
        };
        // Once keyed, every answer must be signed (an unsigned 401/438 may
        // still carry a new nonce). Anything else is ignored, not fatal.
        let unsigned_challenge =
            message.class == Class::Error && message.get(attr::MESSAGE_INTEGRITY).is_none();
        if let Some(key) = self.key
            && !unsigned_challenge
            && !message.verify(&key)
        {
            return;
        }
        let request = self.pending.remove(index).request;
        match message.class {
            Class::Success => self.on_success(request, &message, now),
            Class::Error => self.on_error(request, &message, now),
            _ => {}
        }
    }

    fn on_success(&mut self, request: Request, message: &Message, now: Instant) {
        match request {
            Request::Allocate => {
                let Some(relayed) = message.xor_address(attr::XOR_RELAYED_ADDRESS) else {
                    return self.fail("TURN allocation without a relayed address");
                };
                let lifetime = message.u32(attr::LIFETIME).unwrap_or(600);
                self.relayed = Some(relayed);
                self.state = State::Allocated;
                self.refresh_at = Some(now + refresh_after(lifetime));
                self.events.push_back(TurnEvent::Allocated {
                    relayed,
                    mapped: message.xor_address(attr::XOR_MAPPED_ADDRESS),
                });
            }
            Request::Refresh => {
                let lifetime = message.u32(attr::LIFETIME).unwrap_or(600);
                self.refresh_at = Some(now + refresh_after(lifetime));
            }
            Request::Permission(ip) => {
                let queued = match self.permissions.get_mut(&ip) {
                    Some(p) => {
                        p.granted = true;
                        p.in_flight = false;
                        p.refresh_at = Some(now + PERMISSION_REFRESH);
                        std::mem::take(&mut p.queued)
                    }
                    None => Vec::new(),
                };
                for (peer, data) in queued {
                    self.send_to(peer, &data, now);
                }
            }
            Request::Channel(peer, _) => {
                if let Some(c) = self.channels.get_mut(&peer) {
                    c.bound = true;
                    c.refresh_at = Some(now + CHANNEL_REFRESH);
                }
            }
        }
    }

    fn on_error(&mut self, request: Request, message: &Message, now: Instant) {
        let (code, _) = message.error().unwrap_or((0, String::new()));
        let fresh_nonce = message.get(attr::NONCE).map(<[u8]>::to_vec);
        // 401 on the first, unauthenticated Allocate gives us realm and
        // nonce; 438 means the nonce went stale. Both retry once keyed.
        let retry = match code {
            401 => {
                // Only the first challenge is retried; a second means the
                // credentials are wrong.
                let first = self.key.is_none();
                if let (true, Some(realm), Some(nonce)) =
                    (first, message.text(attr::REALM), fresh_nonce)
                {
                    self.key = Some(stun::long_term_key(&self.username, &realm, &self.password));
                    self.realm = Some(realm);
                    self.nonce = Some(nonce);
                    true
                } else {
                    false
                }
            }
            438 => {
                if let Some(nonce) = fresh_nonce {
                    self.nonce = Some(nonce);
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if retry {
            return self.request(request, now);
        }
        match request {
            Request::Allocate | Request::Refresh => {
                self.fail(&format!("TURN refused the allocation ({code})"));
            }
            Request::Permission(ip) => {
                if let Some(p) = self.permissions.get_mut(&ip) {
                    p.in_flight = false;
                    p.queued.clear();
                }
            }
            Request::Channel(peer, number) => {
                self.channels.remove(&peer);
                self.channel_peers.remove(&number);
            }
        }
    }
}

fn refresh_after(lifetime: u32) -> Duration {
    Duration::from_secs(u64::from(lifetime.saturating_sub(60).max(lifetime / 2)))
}

/// Splits a TCP byte stream into STUN messages and ChannelData frames.
#[derive(Default)]
pub struct StreamFramer {
    buf: Vec<u8>,
}

impl StreamFramer {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn next_frame(&mut self) -> Option<Vec<u8>> {
        if self.buf.len() < 4 {
            return None;
        }
        let len = u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize;
        let total = if (0x40..0x80).contains(&self.buf[0]) {
            (4 + len).div_ceil(4) * 4
        } else {
            stun::HEADER + len
        };
        if self.buf.len() < total {
            return None;
        }
        let frame: Vec<u8> = self.buf.drain(..total).collect();
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scripted server: answers each request the way coturn does.
    struct Server {
        key: [u8; 16],
        nonce: &'static [u8],
        relayed: SocketAddr,
        allowed: Vec<IpAddr>,
        channels: HashMap<u16, SocketAddr>,
        delivered: Vec<(SocketAddr, Vec<u8>)>,
    }

    impl Server {
        fn new() -> Self {
            Self {
                key: stun::long_term_key("alice", "caper.test", "secret"),
                nonce: b"n1",
                relayed: "203.0.113.9:50000".parse().unwrap(),
                allowed: Vec::new(),
                channels: HashMap::new(),
                delivered: Vec::new(),
            }
        }

        fn answer(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
            if (0x40..0x80).contains(&bytes[0]) {
                let number = u16::from_be_bytes([bytes[0], bytes[1]]);
                let len = u16::from_be_bytes([bytes[2], bytes[3]]) as usize;
                let peer = self.channels[&number];
                self.delivered.push((peer, bytes[4..4 + len].to_vec()));
                return None;
            }
            let m = Message::parse(bytes).unwrap();
            if m.class == Class::Indication {
                let peer = m.xor_address(attr::XOR_PEER_ADDRESS).unwrap();
                assert!(self.allowed.contains(&peer.ip()), "sent before permission");
                self.delivered
                    .push((peer, m.get(attr::DATA).unwrap().to_vec()));
                return None;
            }
            if m.get(attr::MESSAGE_INTEGRITY).is_none() || m.get(attr::NONCE) != Some(self.nonce) {
                let mut b = Builder::new(m.method, Class::Error, m.txid);
                b.attr(
                    attr::ERROR_CODE,
                    &[0, 0, 4, if m.get(attr::NONCE).is_some() { 38 } else { 1 }],
                )
                .attr(attr::REALM, b"caper.test")
                .attr(attr::NONCE, self.nonce);
                return Some(b.finish(None));
            }
            assert!(m.verify(&self.key));
            let mut b = Builder::new(m.method, Class::Success, m.txid);
            match m.method {
                stun::ALLOCATE => {
                    b.xor_address(attr::XOR_RELAYED_ADDRESS, self.relayed)
                        .xor_address(
                            attr::XOR_MAPPED_ADDRESS,
                            "198.51.100.4:4000".parse().unwrap(),
                        )
                        .u32(attr::LIFETIME, 600);
                }
                stun::CREATE_PERMISSION => {
                    self.allowed
                        .push(m.xor_address(attr::XOR_PEER_ADDRESS).unwrap().ip());
                }
                stun::CHANNEL_BIND => {
                    let n = m.get(attr::CHANNEL_NUMBER).unwrap();
                    self.channels.insert(
                        u16::from_be_bytes([n[0], n[1]]),
                        m.xor_address(attr::XOR_PEER_ADDRESS).unwrap(),
                    );
                }
                _ => {}
            }
            Some(b.finish(Some(&self.key)))
        }
    }

    fn pump(client: &mut TurnClient, server: &mut Server, now: Instant) {
        while let Some(bytes) = client.poll_transmit() {
            if let Some(reply) = server.answer(&bytes) {
                client.handle_input(&reply, now);
            }
        }
    }

    #[test]
    fn allocates_then_relays_through_permission_and_channel() {
        let now = Instant::now();
        let mut server = Server::new();
        let mut client = TurnClient::new(
            "192.0.2.10:3478".parse().unwrap(),
            Transport::Udp,
            "alice",
            "secret",
        );
        client.start(now);
        pump(&mut client, &mut server, now);
        assert_eq!(
            client.poll_event(),
            Some(TurnEvent::Allocated {
                relayed: server.relayed,
                mapped: Some("198.51.100.4:4000".parse().unwrap()),
            })
        );

        let peer: SocketAddr = "198.51.100.77:9000".parse().unwrap();
        // First datagram waits for the permission, then goes as a Send indication.
        client.send_to(peer, b"check-1", now);
        pump(&mut client, &mut server, now);
        assert_eq!(server.delivered, vec![(peer, b"check-1".to_vec())]);
        // The channel was requested once permission arrived; send again to bind it.
        client.send_to(peer, b"check-2", now);
        pump(&mut client, &mut server, now);
        client.send_to(peer, b"media", now);
        pump(&mut client, &mut server, now);
        assert_eq!(server.delivered.last().unwrap(), &(peer, b"media".to_vec()));
        let channel = *server.channels.keys().next().unwrap();
        assert!((0x4000..=0x4FFF).contains(&channel));

        // Data from the peer arrives on the channel and as a Data indication.
        let mut frame = channel.to_be_bytes().to_vec();
        frame.extend_from_slice(&3u16.to_be_bytes());
        frame.extend_from_slice(b"abc\0");
        client.handle_input(&frame, now);
        assert_eq!(
            client.poll_event(),
            Some(TurnEvent::Data {
                peer,
                data: b"abc".to_vec()
            })
        );
    }

    #[test]
    fn stale_nonce_is_retried_and_lost_requests_fail_the_allocation() {
        let now = Instant::now();
        let mut server = Server::new();
        let mut client = TurnClient::new(
            "192.0.2.10:3478".parse().unwrap(),
            Transport::Udp,
            "alice",
            "secret",
        );
        client.start(now);
        pump(&mut client, &mut server, now);
        assert!(matches!(
            client.poll_event(),
            Some(TurnEvent::Allocated { .. })
        ));
        server.nonce = b"n2";
        let later = now + Duration::from_secs(600);
        client.handle_timeout(later);
        pump(&mut client, &mut server, later);
        assert!(
            client.poll_event().is_none(),
            "438 retried with the new nonce"
        );
        assert!(client.poll_timeout().unwrap() > later + Duration::from_secs(500));

        // A server that stops answering fails the refresh after the retries.
        let mut t = later + Duration::from_secs(600);
        for _ in 0..20 {
            client.handle_timeout(t);
            while client.poll_transmit().is_some() {}
            t += Duration::from_secs(5);
        }
        assert!(matches!(client.poll_event(), Some(TurnEvent::Failed(_))));
    }

    #[test]
    fn stream_framer_splits_and_pads() {
        let mut f = StreamFramer::default();
        let stun = Builder::new(stun::REFRESH, Class::Success, [1; 12]).finish(None);
        let mut bytes = stun.clone();
        bytes.extend_from_slice(&[0x40, 0x00, 0x00, 0x03, b'x', b'y', b'z', 0]);
        f.push(&bytes[..10]);
        assert_eq!(f.next_frame(), None);
        f.push(&bytes[10..]);
        assert_eq!(f.next_frame(), Some(stun));
        assert_eq!(
            f.next_frame(),
            Some(vec![0x40, 0, 0, 3, b'x', b'y', b'z', 0])
        );
        assert_eq!(f.next_frame(), None);
    }
}
