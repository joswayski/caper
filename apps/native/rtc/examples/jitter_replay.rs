//! Replays a `speech_bench` trace (`CAPER_TRACE`) through the jitter buffer
//! alone: the same packets arriving at the same times, pulled every 10 ms.
//! Deterministic, so receive-side changes compare without network noise.
//!
//! cargo run --release -p caper-rtc --example jitter_replay -- <trace> <out.wav>

use caper_rtc::jitter::JitterBuffer;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[path = "support/wav.rs"]
mod wav;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&args[1]).unwrap();
    let mut sent = HashMap::new();
    let mut arrivals: Vec<(u64, u64, u64)> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "sent" => {
                let bytes = (0..f[2].len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&f[2][i..i + 2], 16).unwrap())
                    .collect::<Vec<u8>>();
                sent.insert(f[1].parse::<u64>().unwrap(), bytes);
            }
            "recv" => arrivals.push((
                f[1].parse().unwrap(),
                f[2].parse().unwrap(),
                f[3].parse().unwrap(),
            )),
            _ => {}
        }
    }
    let steps = arrivals.iter().map(|a| a.2).max().unwrap_or(0) + 1;
    let start = Instant::now();
    let mut jitter = JitterBuffer::new(1).unwrap();
    let mut played = Vec::new();
    let mut next = arrivals.iter().peekable();
    for step in 0..steps {
        while let Some((rtp, at, _)) = next.next_if(|a| a.2 == step) {
            jitter.push(*rtp, start + Duration::from_micros(*at), &sent[rtp]);
        }
        played.extend(jitter.pull_at(start + Duration::from_millis(step * 10)));
    }
    wav::write_wav(&args[2], &played);
    println!(
        "lost {}/{}; {:?}",
        sent.len() - arrivals.len(),
        sent.len(),
        jitter.stats()
    );
}
