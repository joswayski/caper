//! Screen-share codec bench: encodes raw I420 with `video::ScreenEncoder`,
//! decodes it, and writes what a viewer would show (the last picture again
//! when a frame was skipped), for scoring against the source with ffmpeg's
//! ssim filter. Prints the bitrate reached and the encoder's CPU per second
//! of video.
//!
//! cargo run --release -p caper-rtc --example screen_bench -- <in.yuv> <width> <height> <fps> <kbps> <out.yuv>

use caper_rtc::video::{ScreenDecoder, ScreenEncoder};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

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
    while input.read_exact(&mut frame).is_ok() {
        let start = Instant::now();
        let unit = encoder.encode(&frame, width, height).unwrap();
        encode_time += start.elapsed();
        bytes += unit.len();
        frames += 1;
        if unit.is_empty() {
            skipped += 1;
        } else if let Some((picture, _, _)) = decoder.decode(&unit).unwrap() {
            shown = picture;
        }
        output.write_all(&shown).unwrap();
    }
    let seconds = frames as f32 / fps;
    println!(
        "openh264: {frames} frames ({skipped} skipped), {:.0} kbps, encode CPU {:.1}% of one core",
        bytes as f32 * 8.0 / seconds / 1_000.0,
        encode_time.as_secs_f32() / seconds * 100.0
    );
}
