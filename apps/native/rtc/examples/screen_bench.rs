//! Screen-share codec bench: encodes raw I420 with `video::ScreenEncoder`,
//! decodes it, and writes what a viewer would show (the last picture again
//! when a frame was skipped), for scoring against the source with ffmpeg's
//! ssim filter. Prints the bitrate reached and the encoder's CPU per second
//! of video, and how bursty it was: the largest frame and the peak bitrate
//! over any 200 ms (what a link at the target rate would have to queue).
//!
//! cargo run --release -p caper-rtc --example screen_bench -- <in.yuv> <width> <height> <fps> <kbps> <out.yuv>

use caper_rtc::video::{ScreenDecoder, ScreenEncoder};
use std::io::{Read, Write};
use std::time::{Duration, Instant};
use str0m::format::Codec;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (width, height): (usize, usize) = (args[2].parse().unwrap(), args[3].parse().unwrap());
    let fps: f32 = args[4].parse().unwrap();
    let kbps: u32 = args[5].parse().unwrap();
    let mut input = std::io::BufReader::new(std::fs::File::open(&args[1]).unwrap());
    let mut output = std::io::BufWriter::new(std::fs::File::create(&args[6]).unwrap());
    let mut encoder = ScreenEncoder::new(kbps * 1_000, fps).unwrap();
    let mut decoder = ScreenDecoder::new().unwrap();
    let mut frame = vec![0u8; width * height * 3 / 2];
    let mut shown = frame.clone();
    let (mut bytes, mut frames, mut skipped) = (0usize, 0usize, 0usize);
    let mut encode_time = Duration::ZERO;
    let mut sizes = Vec::new();
    while input.read_exact(&mut frame).is_ok() {
        let start = Instant::now();
        let unit = encoder.encode(&frame, width, height).unwrap();
        encode_time += start.elapsed();
        bytes += unit.len();
        sizes.push(unit.len());
        frames += 1;
        if unit.is_empty() {
            skipped += 1;
        } else if let Some((picture, _, _)) = decoder.decode(Codec::Vp8, &unit).unwrap() {
            shown = picture;
        }
        output.write_all(&shown).unwrap();
    }
    let seconds = frames as f32 / fps;
    let window = ((fps / 5.0).round() as usize).max(1);
    let peak = sizes
        .windows(window.min(sizes.len()).max(1))
        .map(|w| w.iter().sum::<usize>())
        .max()
        .unwrap_or(0);
    println!(
        "vp8: {frames} frames ({skipped} skipped), {:.0} kbps, encode CPU {:.1}% of one core, \
         largest frame {} KB, peak 200 ms {:.0} kbps",
        bytes as f32 * 8.0 / seconds / 1_000.0,
        encode_time.as_secs_f32() / seconds * 100.0,
        sizes.iter().max().unwrap_or(&0) / 1_000,
        peak as f32 * 8.0 * 5.0 / 1_000.0
    );
}
