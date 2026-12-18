//! caper-media: Caper Desktop's media helper on Windows, in place of an
//! FFmpeg executable. Caper runs it as a separate process for each job, so
//! a malformed file can only crash the helper. One command per run:
//!
//! - `probe <input>`: the video's streams as JSON;
//! - `transcode <input> <output.mp4> <plan JSON>`: H.264/AAC MP4, with
//!   `out_time_us=` progress lines;
//! - `poster <input> <at ms> <width> <height>`: one upright RGB frame;
//! - `video <input> <start ms> <width> <height> <fps> <loop 0|1>`: the
//!   player's BGRA frames at a constant rate;
//! - `audio <input> <start ms>`: the player's 48 kHz stereo float PCM;
//! - `voice <input.wav> <output.m4a>`: a voice message as AAC;
//! - `still <file>`: a HEIC or AVIF photo upright, as a `width height p3`
//!   line and RGBA pixels.
//!
//! Inputs are file paths or the app's loopback `http://` media URLs.

#![cfg_attr(not(windows), allow(dead_code))]

mod audio;
mod av1;
#[cfg(windows)]
mod codecs;
mod heif;
mod hevc;
#[cfg(windows)]
mod jobs;
#[cfg(windows)]
mod mf;
mod mp4;
mod picture;

use std::io::Write;
use std::process::ExitCode;

/// Photos larger than this are refused.
const MAX_STILL_BYTES: u64 = 256 * 1024 * 1024;

fn still(path: &str) -> Result<(), String> {
    let size = std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if size > MAX_STILL_BYTES {
        return Err("too large".into());
    }
    let file = std::fs::read(path).map_err(|error| error.to_string())?;
    let still = heif::decode(&file).ok_or("not a HEIC or AVIF photo")?;
    let frame = &still.frame;
    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "{} {} {}",
        frame.width,
        frame.height,
        u8::from(still.display_p3)
    )
    .and_then(|()| stdout.write_all(&frame.to_rgb(&[0, 1, 2, 3])))
    .and_then(|()| stdout.flush())
    .map_err(|error| error.to_string())
}

#[cfg(windows)]
fn run(args: &[String]) -> Result<(), String> {
    let number = |index: usize| -> Result<i64, String> {
        args.get(index)
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| format!("argument {index}"))
    };
    let text = |index: usize| -> Result<&str, String> {
        args.get(index)
            .map(String::as_str)
            .ok_or_else(|| format!("argument {index}"))
    };
    if text(0)? == "still" {
        return still(text(1)?);
    }
    mf::start()?;
    match text(0)? {
        "probe" => {
            let probe = jobs::probe(text(1)?)?;
            println!("{probe}");
            Ok(())
        }
        "transcode" => jobs::transcode(text(1)?, text(2)?, text(3)?),
        "poster" => {
            let rgb = jobs::poster(
                text(1)?,
                number(2)?,
                number(3)? as usize,
                number(4)? as usize,
            )?;
            std::io::stdout()
                .lock()
                .write_all(&rgb)
                .map_err(|error| error.to_string())
        }
        "video" => jobs::video(
            text(1)?,
            number(2)?,
            number(3)? as usize,
            number(4)? as usize,
            text(5)?.parse().map_err(|_| "fps")?,
            text(6)? == "1",
        ),
        "audio" => jobs::audio(text(1)?, number(2)?),
        "voice" => jobs::voice(text(1)?, text(2)?),
        other => Err(format!("unknown command {other}")),
    }
}

/// Elsewhere only stills: Linux keeps FFmpeg, and tests decode photos.
#[cfg(not(windows))]
fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("still") => still(args.get(1).ok_or("argument 1")?),
        _ => Err("only stills are decoded on this platform".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("caper-media: {error}");
            ExitCode::FAILURE
        }
    }
}
