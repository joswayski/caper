//! A userspace network emulator for comparing media stacks on one machine
//! (this orb's kernel has no `tc netem`). Two peers reach each other through
//! it once their SDP candidates are replaced with its addresses (`via`):
//!
//! A ⇄ `to_a` (A's view of B) … `to_b` (B's view of A) ⇄ B
//!
//! Each peer's address is learned from what it sends, so a peer whose address
//! appears only in its answer (Chromium) needs no setup. Only media (RTP and
//! RTCP) is impaired; STUN and DTLS pass untouched so setup is identical for
//! every stack. Each direction draws from its own seeded generators, one for
//! RTP and one for RTCP, so the n-th RTP packet meets the same fate whatever
//! RTCP a stack sends: every stack sees the same loss pattern.
#![allow(dead_code)]

use std::collections::BinaryHeap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One direction's impairments.
#[derive(Clone, Copy, Debug)]
pub struct Condition {
    /// Independent random loss, 0–1.
    pub loss: f64,
    /// Gilbert-Elliott bursts: chance per packet of entering the bad state
    /// and of leaving it. Everything in the bad state is lost.
    pub burst: Option<(f64, f64)>,
    /// Fixed one-way delay.
    pub delay: Duration,
    /// Extra delay drawn uniformly per packet; packets may overtake each other.
    pub jitter: Duration,
    /// Bandwidth cap in bits per second from `cap_after` on, with a 200 ms
    /// drop-tail queue.
    pub cap_bps: Option<u64>,
    pub cap_after: Duration,
}

impl Condition {
    pub const CLEAN: Self = Self {
        loss: 0.0,
        burst: None,
        delay: Duration::from_millis(20),
        jitter: Duration::ZERO,
        cap_bps: None,
        cap_after: Duration::ZERO,
    };

    /// Named conditions for the benchmark suite.
    pub fn named(name: &str) -> Option<Self> {
        let c = Self::CLEAN;
        Some(match name {
            "clean" => c,
            "loss5" => Self { loss: 0.05, ..c },
            "loss10" => Self { loss: 0.10, ..c },
            "loss20" => Self { loss: 0.20, ..c },
            "loss30" => Self { loss: 0.30, ..c },
            // About 10% loss in bursts averaging three packets.
            "burst" => Self {
                burst: Some((0.037, 0.33)),
                ..c
            },
            // 20 to 140 ms each way: up to 120 ms of jitter, heavy reordering.
            "jitter" => Self {
                jitter: Duration::from_millis(120),
                ..c
            },
            // 40 kbit/s from 4 s on: less than 32 kbit/s Opus in 20 ms
            // packets needs once IP, UDP, RTP and SRTP headers are counted.
            "squeeze" => Self {
                cap_bps: Some(40_000),
                cap_after: Duration::from_secs(4),
                ..c
            },
            _ => return None,
        })
    }
}

struct Due {
    at: Instant,
    order: u64,
    /// 0: deliver to A out of `to_a`; 1: to B out of `to_b`.
    toward: usize,
    data: Vec<u8>,
}

impl PartialEq for Due {
    fn eq(&self, other: &Self) -> bool {
        (self.at, self.order) == (other.at, other.order)
    }
}
impl Eq for Due {}
impl PartialOrd for Due {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Due {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Earliest first out of the max-heap.
        (other.at, other.order).cmp(&(self.at, self.order))
    }
}

/// One seeded draw sequence and its Gilbert-Elliott state.
struct Draws {
    rng: fastrand::Rng,
    bad: bool,
}

impl Draws {
    /// Whether the next packet is lost, and its share of the jitter.
    fn next(&mut self, c: &Condition) -> (bool, f64) {
        if let Some((enter, leave)) = c.burst {
            let draw = self.rng.f64();
            self.bad = if self.bad {
                draw >= leave
            } else {
                draw < enter
            };
        }
        let random_loss = self.rng.f64() < c.loss;
        (self.bad || random_loss, self.rng.f64())
    }
}

struct Lane {
    condition: Condition,
    rtp: Draws,
    rtcp: Draws,
    /// When the capped link finishes sending what it has queued.
    busy_until: Instant,
    sent: u64,
    lost: u64,
}

impl Lane {
    /// When the datagram arrives, or None when it is lost.
    fn admit(&mut self, data: &[u8], now: Instant, start: Instant) -> Option<Instant> {
        let media = data.first().is_some_and(|b| (128..192).contains(b));
        if !media {
            return Some(now);
        }
        // RFC 5761: RTCP packet types 192–223 sit where RTP has its marker
        // bit and payload type.
        let rtcp = data.get(1).is_some_and(|b| (192..224).contains(b));
        let c = self.condition;
        let (lost, jitter) = if rtcp {
            self.rtcp.next(&c)
        } else {
            self.sent += 1;
            self.rtp.next(&c)
        };
        if lost {
            self.lost += u64::from(!rtcp);
            return None;
        }
        let mut leaves = now;
        if let Some(bps) = c.cap_bps
            && now.duration_since(start) >= c.cap_after
        {
            let begin = self.busy_until.max(now);
            if begin.duration_since(now) > Duration::from_millis(200) {
                self.lost += 1;
                return None;
            }
            // 28 bytes of IP and UDP headers on top of the datagram.
            let bits = (data.len() as u64 + 28) * 8;
            self.busy_until = begin + Duration::from_micros(bits * 1_000_000 / bps);
            leaves = self.busy_until;
        }
        Some(leaves + c.delay + c.jitter.mul_f64(jitter))
    }
}

pub struct Netem {
    /// Give A this as B's address, and B `to_b` as A's.
    pub to_a: SocketAddr,
    pub to_b: SocketAddr,
    stop: Arc<AtomicBool>,
    stats: Arc<Mutex<(u64, u64, u64, u64)>>,
}

impl Netem {
    pub fn start(a_to_b: Condition, b_to_a: Condition) -> Self {
        let x = UdpSocket::bind("127.0.0.1:0").unwrap(); // A talks to x
        let y = UdpSocket::bind("127.0.0.1:0").unwrap(); // B talks to y
        let (to_a, to_b) = (x.local_addr().unwrap(), y.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new((0, 0, 0, 0)));
        // The peers' own addresses, learned from their traffic: [A, B].
        let peers = Arc::new(Mutex::new([None::<SocketAddr>; 2]));
        let start = Instant::now();
        let queue = Arc::new(Mutex::new(BinaryHeap::<Due>::new()));
        let lane = |condition, seed| Lane {
            condition,
            rtp: Draws {
                rng: fastrand::Rng::with_seed(seed),
                bad: false,
            },
            rtcp: Draws {
                rng: fastrand::Rng::with_seed(seed + 100),
                bad: false,
            },
            busy_until: start,
            sent: 0,
            lost: 0,
        };
        // NETEM_SEED picks another loss and jitter pattern, the same for
        // every stack run with it.
        let seed: u64 = std::env::var("NETEM_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let lanes = Arc::new(Mutex::new([
            lane(a_to_b, 11 + seed * 1_000),
            lane(b_to_a, 23 + seed * 1_000),
        ]));
        // x hears A (lane 0, toward B); y hears B (lane 1, toward A).
        for (socket, from) in [
            (x.try_clone().unwrap(), 0usize),
            (y.try_clone().unwrap(), 1),
        ] {
            let (queue, lanes, stop, stats, peers) = (
                queue.clone(),
                lanes.clone(),
                stop.clone(),
                stats.clone(),
                peers.clone(),
            );
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                socket
                    .set_read_timeout(Some(Duration::from_millis(50)))
                    .unwrap();
                let mut order = (from as u64) << 62;
                while !stop.load(Ordering::Relaxed) {
                    let Ok((n, source)) = socket.recv_from(&mut buf) else {
                        continue;
                    };
                    peers.lock().unwrap()[from] = Some(source);
                    let now = Instant::now();
                    let mut lanes = lanes.lock().unwrap();
                    if let Some(at) = lanes[from].admit(&buf[..n], now, start) {
                        order += 1;
                        queue.lock().unwrap().push(Due {
                            at,
                            order,
                            toward: 1 - from,
                            data: buf[..n].to_vec(),
                        });
                    }
                    *stats.lock().unwrap() =
                        (lanes[0].sent, lanes[0].lost, lanes[1].sent, lanes[1].lost);
                }
            });
        }
        {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let now = Instant::now();
                    loop {
                        let mut q = queue.lock().unwrap();
                        if q.peek().is_none_or(|d| d.at > now) {
                            break;
                        }
                        let due = q.pop().unwrap();
                        drop(q);
                        // A peer not heard from yet gets nothing; ICE retransmits.
                        let Some(to) = peers.lock().unwrap()[due.toward] else {
                            continue;
                        };
                        let out = if due.toward == 0 { &x } else { &y };
                        let _ = out.send_to(&due.data, to);
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
            });
        }
        Self {
            to_a,
            to_b,
            stop,
            stats,
        }
    }

    /// Media packets sent and lost, A→B then B→A.
    pub fn stats(&self) -> (u64, u64, u64, u64) {
        *self.stats.lock().unwrap()
    }
}

impl Drop for Netem {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The SDP with its candidates replaced by one UDP host candidate at `to`
/// per media section, so the other peer can only reach it through the
/// emulator.
pub fn via(sdp: &str, to: SocketAddr) -> String {
    let candidate = format!(
        "a=candidate:1 1 udp 2130706431 {} {} typ host\r\n",
        to.ip(),
        to.port()
    );
    let mut placed = false;
    let mut out = String::new();
    for line in sdp.split_inclusive('\n') {
        if line.starts_with("m=") {
            placed = false;
        }
        if line.starts_with("a=candidate:") {
            if !placed {
                out.push_str(&candidate);
                placed = true;
            }
            continue;
        }
        out.push_str(line);
    }
    out
}
