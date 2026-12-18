//! The helper's commands on Windows: probe, transcode, poster, the player's
//! video and audio streams, and voice-note encoding. Each writes its result
//! to stdout (JSON, raw pixels or PCM, or `out_time_us=` progress lines) in
//! the shapes Caper read from FFmpeg.

use std::io::Write;

use serde_json::{Value, json};

use crate::audio::Converter;
use crate::mf::{
    self, AudioOut, AudioReader, CompressedAudio, Result, Source, VideoOut, VideoReader, Writer,
};
use crate::picture::{Frame, Kernel};

/// 100 ns units per millisecond.
const MS: i64 = 10_000;

/// Upright at `width`×`height`: scaled before turning, so a 4K frame is
/// never turned at full size.
fn upright(frame: &Frame, rotation: u16, width: usize, height: usize, kernel: Kernel) -> Frame {
    let (scaled_width, scaled_height) = if rotation % 180 == 90 {
        (height, width)
    } else {
        (width, height)
    };
    frame
        .scale(scaled_width, scaled_height, kernel)
        .rotate(rotation)
}

fn even(size: u64) -> usize {
    ((size / 2) * 2).max(2) as usize
}

pub fn probe(input: &str) -> Result<Value> {
    let source = Source::open(input)?;
    let duration_ms = source.duration.map(|duration| duration / MS);
    let total_kbps = match (source.size, duration_ms) {
        (Some(size), Some(duration)) if duration > 0 => Some(size * 8 / duration as u64),
        _ => None,
    };
    let video = match &source.video {
        None => Value::Null,
        Some(track) => {
            // The first frame gives the exact size and, for HEVC and AV1,
            // the colour from the bitstream.
            // No decoder (VP9 without Windows' extension, or no Media
            // Foundation at all) fails the probe: the upload goes up
            // unchanged and the viewer offers the browser.
            let mut reader = VideoReader::open(input)?;
            let first = reader.next().ok().flatten();
            // After a frame: whether the graphics card decodes is known then.
            let decoder = reader.decoder_name();
            let (mut width, mut height) = first
                .as_ref()
                .map_or((track.width as usize, track.height as usize), |frame| {
                    (frame.width, frame.height)
                });
            if track.rotation % 180 == 90 {
                std::mem::swap(&mut width, &mut height);
            }
            let color = first.map(|frame| frame.color).unwrap_or_default();
            let color_codes = [
                color.primaries,
                color.transfer,
                color.matrix,
                u8::from(color.full_range),
            ];
            let measured = Source::open(input)
                .ok()
                .and_then(|fresh| fresh.measured_fps(24));
            let fps = match (track.fps, measured) {
                (Some(stated), Some(measured)) if (stated - measured).abs() / measured > 0.05 => {
                    Some(measured)
                }
                (stated, measured) => stated.or(measured),
            };
            json!({
                "codec": mf::codec_name(&track.subtype),
                "width": width,
                "height": height,
                "kbps": track.bitrate.map(|bitrate| bitrate / 1000),
                "fps": fps.map(|fps| (fps * 100.0).round() / 100.0),
                "hdr": color.hdr(),
                "display_p3": color.display_p3(),
                // Diagnostics: which decoder reads it, and the H.273 colour
                // (primaries, transfer, matrix, full range) it reports.
                "decoder": decoder,
                "color": color_codes,
            })
        }
    };
    let audio = source.audio.as_ref().map_or(Value::Null, |track| {
        json!({
            "codec": mf::codec_name(&track.subtype),
            "channels": track.channels,
            "kbps": track.bitrate.map(|bitrate| bitrate / 1000),
        })
    });
    Ok(json!({
        "duration_ms": duration_ms,
        "total_kbps": total_kbps,
        "video": video,
        "audio": audio,
    }))
}

/// The transcode's plan, as caper-client sends it.
struct Plan {
    width: usize,
    height: usize,
    kbps: u32,
    audio_kbps: u32,
    duration_ms: u64,
    /// The sender's turn (clockwise) and crop of the turned frame.
    edit: Option<(u16, [usize; 4])>,
}

fn plan(value: &Value) -> Result<Plan> {
    let number = |key: &str| value[key].as_u64().ok_or(format!("plan: {key}"));
    let edit = match &value["edit"] {
        Value::Null => None,
        edit => {
            let crop: Vec<usize> = edit["crop"]
                .as_array()
                .ok_or("plan: crop")?
                .iter()
                .map(|value| value.as_u64().unwrap_or(0) as usize)
                .collect();
            Some((
                edit["rotation"].as_u64().unwrap_or(0) as u16,
                crop.try_into().map_err(|_| "plan: crop")?,
            ))
        }
    };
    Ok(Plan {
        width: even(number("width")?),
        height: even(number("height")?),
        kbps: number("kbps")? as u32,
        audio_kbps: number("audio_kbps").unwrap_or(128) as u32,
        duration_ms: number("duration_ms").unwrap_or(0),
        edit,
    })
}

/// Audio for the output: AAC of at most two channels is copied, anything
/// else Windows decodes is encoded to AAC.
enum AudioIn {
    None,
    Copy(CompressedAudio),
    Encode {
        reader: AudioReader,
        converter: Converter,
        rate: u32,
        channels: u32,
        written: i64,
    },
}

fn encoded_audio(input: &str, channels: u32) -> Result<(AudioIn, u32, u32)> {
    let reader = AudioReader::open(input)?;
    let rate = if matches!(reader.rate, 44_100 | 48_000) {
        reader.rate
    } else {
        48_000
    };
    let channels = channels.clamp(1, 2);
    let converter = Converter::new(reader.rate, reader.channels, rate, channels as usize);
    Ok((
        AudioIn::Encode {
            reader,
            converter,
            rate,
            channels,
            written: 0,
        },
        rate,
        channels,
    ))
}

fn open_writer(
    input: &str,
    output: &str,
    source: &Source,
    video: &VideoOut,
    audio_bitrate: u32,
) -> Result<(Writer, AudioIn)> {
    let Some(track) = &source.audio else {
        return Ok((
            Writer::create(output, Some(video), AudioOut::None)?,
            AudioIn::None,
        ));
    };
    let mut failure = String::from("audio");
    if mf::codec_name(&track.subtype) == "aac" && track.channels <= 2 {
        match Writer::create(output, Some(video), AudioOut::Copy(track.native.clone())) {
            Ok(writer) => return Ok((writer, AudioIn::Copy(CompressedAudio::open(input)?))),
            Err(error) => failure = format!("{failure}; copy: {error}"),
        }
    }
    for bitrate in mf::aac_bitrates(audio_bitrate) {
        let (audio, rate, channels) = encoded_audio(input, track.channels)?;
        match Writer::create(
            output,
            Some(video),
            AudioOut::Encode {
                rate,
                channels,
                bitrate,
            },
        ) {
            Ok(writer) => return Ok((writer, audio)),
            Err(error) => failure = format!("{failure}; {bitrate}: {error}"),
        }
    }
    Err(failure)
}

impl AudioIn {
    /// Writes audio up to `until` (100 ns), or all of it.
    fn pump(&mut self, writer: &Writer, until: Option<i64>) -> Result<()> {
        match self {
            AudioIn::None => Ok(()),
            AudioIn::Copy(source) => loop {
                if let Some(until) = until
                    && source.peek_time().is_some_and(|time| time > until)
                {
                    return Ok(());
                }
                let Some((time, duration, data)) = source.next()? else {
                    *self = AudioIn::None;
                    return Ok(());
                };
                writer.copy_audio(&data, time.max(0), duration)?;
            },
            AudioIn::Encode {
                reader,
                converter,
                rate,
                channels,
                written,
            } => loop {
                let at = *written * 10_000_000 / i64::from(*rate);
                if until.is_some_and(|until| at > until) {
                    return Ok(());
                }
                let Some((_, samples)) = reader.next()? else {
                    *self = AudioIn::None;
                    return Ok(());
                };
                let pcm: Vec<i16> = converter
                    .push(&samples)
                    .iter()
                    .map(|value| (value.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                    .collect();
                if pcm.is_empty() {
                    continue;
                }
                let frames = (pcm.len() / *channels as usize) as i64;
                let duration = frames * 10_000_000 / i64::from(*rate);
                writer.write_pcm(&pcm, at, duration)?;
                *written += frames;
            },
        }
    }
}

pub fn transcode(input: &str, output: &str, plan_json: &str) -> Result<()> {
    let plan = plan(&serde_json::from_str(plan_json).map_err(|error| error.to_string())?)?;
    let source = Source::open(input)?;
    let track = source.video.clone().ok_or("no video")?;
    let fps = track
        .fps
        .or_else(|| Source::open(input).ok()?.measured_fps(24))
        .filter(|fps| fps.is_finite() && *fps > 0.0)
        .unwrap_or(30.0)
        .min(240.0);
    let video_out = VideoOut {
        width: plan.width as u32,
        height: plan.height as u32,
        rate: ((fps * 1000.0).round() as u32, 1000),
        bitrate: plan.kbps * 1000,
    };
    let (writer, mut audio) =
        open_writer(input, output, &source, &video_out, plan.audio_kbps * 1000)?;
    let frame_duration = (10_000_000.0 / f64::from(fps)).round() as i64;
    // Decoding, converting and encoding run side by side, a couple of frames
    // apart, so a frame takes as long as the slowest of them, not all three.
    let (sender, decoded) = std::sync::mpsc::sync_channel::<Result<Frame>>(2);
    let path = input.to_owned();
    std::thread::spawn(move || {
        let decode = || -> Result<()> {
            mf::enter_thread()?;
            let mut reader = VideoReader::open(&path)?;
            while let Some(frame) = reader.next()? {
                if sender.send(Ok(frame)).is_err() {
                    return Ok(());
                }
            }
            Ok(())
        };
        if let Err(error) = decode() {
            let _ = sender.send(Err(error));
        }
    });
    // NV12 for the encoder, with its time and duration (until the next
    // frame, or one frame's worth for the last).
    let (sender, converted) = std::sync::mpsc::sync_channel::<Result<(Vec<u8>, i64, i64)>>(2);
    let (width, height, edit, rotation) = (plan.width, plan.height, plan.edit, track.rotation);
    std::thread::spawn(move || {
        let convert = |frame: &Frame, next_pts: Option<i64>| {
            let image = match edit {
                Some((turn, [left, top, crop_width, crop_height])) => frame
                    .rotate(rotation)
                    .rotate(turn)
                    .crop(left, top, crop_width, crop_height)
                    .scale(width, height, Kernel::Bicubic),
                None => upright(frame, rotation, width, height, Kernel::Bicubic),
            };
            let duration = next_pts.map_or(frame_duration, |next| (next - frame.pts).max(1));
            (image.to_nv12(), frame.pts.max(0), duration)
        };
        let mut previous: Option<Frame> = None;
        for frame in decoded {
            let frame = match frame {
                Ok(frame) => frame,
                Err(error) => {
                    let _ = sender.send(Err(error));
                    return;
                }
            };
            if let Some(last) = previous.take()
                && sender.send(Ok(convert(&last, Some(frame.pts)))).is_err()
            {
                return;
            }
            previous = Some(frame);
        }
        if let Some(last) = previous {
            let _ = sender.send(Ok(convert(&last, None)));
        }
    });
    let mut stdout = std::io::stdout().lock();
    let mut any = false;
    for item in converted {
        let (nv12, time, duration) = item?;
        any = true;
        audio.pump(&writer, Some(time))?;
        writer.write_video(&nv12, time, duration)?;
        let _ = writeln!(stdout, "out_time_us={}", (time + duration) / 10);
        let _ = stdout.flush();
    }
    if !any {
        return Err("no frames".into());
    }
    audio.pump(&writer, None)?;
    writer.finish()?;
    let _ = writeln!(stdout, "out_time_us={}", plan.duration_ms * 1000);
    Ok(())
}

/// One frame at or after `at_ms` (the last one if the video is shorter),
/// upright at `width`×`height`, as RGB.
pub fn poster(input: &str, at_ms: i64, width: usize, height: usize) -> Result<Vec<u8>> {
    let mut reader = VideoReader::open(input)?;
    let rotation = reader.track().rotation;
    if at_ms > 0 {
        reader.seek(at_ms * MS)?;
    }
    let mut chosen = None;
    while let Some(frame) = reader.next()? {
        let reached = frame.pts >= at_ms * MS;
        chosen = Some(frame);
        if reached {
            break;
        }
    }
    let frame = chosen.ok_or("no frames")?;
    Ok(upright(&frame, rotation, width, height, Kernel::Bicubic).to_rgb(&[0, 1, 2]))
}

/// The player's pictures: BGRA frames at a constant `fps` from `start_ms`,
/// each the source frame showing at that time. `looping` starts over at
/// the end, for ever.
pub fn video(
    input: &str,
    start_ms: i64,
    width: usize,
    height: usize,
    fps: f32,
    looping: bool,
) -> Result<()> {
    let rotation = Source::open(input)?.video.ok_or("no video")?.rotation;
    let interval = 10_000_000.0 / f64::from(fps.clamp(1.0, 60.0));
    // Decoding runs on its own thread, a frame or two ahead, while this one
    // scales and converts: a frame takes the longer of the two, not both.
    let (sender, frames) = std::sync::mpsc::sync_channel::<Result<Frame>>(2);
    let path = input.to_owned();
    std::thread::spawn(move || {
        let decode = || -> Result<()> {
            mf::enter_thread()?;
            let mut reader = VideoReader::open(&path)?;
            if start_ms > 0 {
                reader.seek(start_ms * MS)?;
            }
            // Each pass through the file adds its length to the timestamps.
            let (mut offset, mut last_pts, mut any) = (0_i64, 0_i64, false);
            let mut pace = Pace::default();
            loop {
                let started = std::time::Instant::now();
                let mut frame = match reader.next()? {
                    Some(frame) => frame,
                    None if looping && any => {
                        offset += last_pts + interval as i64;
                        reader.seek(0)?;
                        pace = Pace::default();
                        match reader.next()? {
                            Some(frame) => frame,
                            None => return Ok(()),
                        }
                    }
                    None => return Ok(()),
                };
                if pace.behind(frame.pts, started.elapsed()) && reader.lighten() {
                    pace = Pace::default();
                }
                any = true;
                last_pts = frame.pts;
                frame.pts += offset;
                if sender.send(Ok(frame)).is_err() {
                    // The player went away.
                    return Ok(());
                }
            }
        };
        if let Err(error) = decode() {
            let _ = sender.send(Err(error));
        }
    });
    let mut stdout =
        std::io::BufWriter::with_capacity(width * height * 4, std::io::stdout().lock());
    let (mut current, mut upcoming): (Option<Frame>, Option<Frame>) = (None, None);
    let mut shown: Option<Vec<u8>> = None;
    for index in 0_u64.. {
        let time = start_ms * MS + (index as f64 * interval).round() as i64;
        let mut advanced = current.is_none();
        loop {
            if upcoming.is_none() {
                // Closed: the decoder reached the end.
                upcoming = frames.recv().ok().transpose()?;
            }
            match upcoming.take() {
                Some(frame) if current.is_none() || frame.pts <= time => {
                    current = Some(frame);
                    advanced = true;
                }
                Some(frame) => {
                    upcoming = Some(frame);
                    break;
                }
                None => break,
            }
        }
        let Some(frame) = &current else { return Ok(()) };
        // The end: the last frame has had its time.
        if upcoming.is_none() && !looping && time > frame.pts + interval as i64 {
            return Ok(());
        }
        if advanced || shown.is_none() {
            shown = Some(
                upright(frame, rotation, width, height, Kernel::Bilinear).to_rgb(&[2, 1, 0, 3]),
            );
        }
        if stdout
            .write_all(shown.as_deref().unwrap_or_default())
            .is_err()
            || stdout.flush().is_err()
        {
            // The player went away.
            return Ok(());
        }
    }
    Ok(())
}

/// Whether decoding keeps up with playback: over each stretch of about
/// half a second of video, the time spent decoding against the video time
/// it covered. Waiting for the player to take frames does not count.
#[derive(Default)]
struct Pace {
    /// The stretch's first frame time, once one has decoded.
    from: Option<i64>,
    busy: std::time::Duration,
}

impl Pace {
    /// Adds a frame at `pts` that took `took` to decode. True when a full
    /// stretch took more than 90% of its own length, leaving too little time
    /// to convert frames and no room for slower moments.
    fn behind(&mut self, pts: i64, took: std::time::Duration) -> bool {
        let Some(from) = self.from else {
            // The first frame includes opening the decoder.
            self.from = Some(pts);
            return false;
        };
        self.busy += took;
        let span = pts - from;
        if span < 500 * MS {
            return false;
        }
        let behind = self.busy.as_nanos() > (span as u128 * 100) * 9 / 10;
        *self = Self {
            from: Some(pts),
            busy: std::time::Duration::ZERO,
        };
        behind
    }
}

/// The player's sound: 48 kHz stereo float PCM from `start_ms`. A video
/// without sound writes nothing.
pub fn audio(input: &str, start_ms: i64) -> Result<()> {
    let Ok(reader) = AudioReader::open(input) else {
        return Ok(());
    };
    let start = start_ms * MS;
    if start > 0 {
        reader.seek(start)?;
    }
    let mut converter = Converter::new(reader.rate, reader.channels, 48_000, 2);
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    while let Some((time, samples)) = reader.next()? {
        // Skip what comes before the start (seeks land on a packet before it).
        let skip = ((start - time).max(0) as u64 * u64::from(reader.rate) / 10_000_000) as usize
            * reader.channels;
        let samples = &samples[skip.min(samples.len())..];
        let bytes: Vec<u8> = converter
            .push(samples)
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        if stdout.write_all(&bytes).is_err() {
            return Ok(());
        }
    }
    let _ = stdout.flush();
    Ok(())
}

/// A voice message: 48 kHz mono 16-bit WAV to AAC in MP4 at 48 kb/s, or
/// the lowest bitrate Windows' encoder takes.
pub fn voice(input: &str, output: &str) -> Result<()> {
    let wav = std::fs::read(input).map_err(|error| error.to_string())?;
    let at = wav
        .windows(4)
        .position(|window| window == b"data")
        .ok_or("no WAV data")?;
    let pcm: Vec<i16> = wav[(at + 8).min(wav.len())..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    let mut failure = String::from("voice");
    for bitrate in [48_000, 96_000] {
        let writer = match Writer::create(
            output,
            None,
            AudioOut::Encode {
                rate: 48_000,
                channels: 1,
                bitrate,
            },
        ) {
            Ok(writer) => writer,
            Err(error) => {
                failure = format!("{failure}; {bitrate}: {error}");
                continue;
            }
        };
        // About 100 ms a sample.
        for (index, chunk) in pcm.chunks(4800).enumerate() {
            let time = index as i64 * 1_000_000;
            writer
                .write_pcm(chunk, time, chunk.len() as i64 * 10_000_000 / 48_000)
                .map_err(|error| format!("{failure}; {bitrate}: {error}"))?;
        }
        return writer
            .finish()
            .map_err(|error| format!("{failure}; {bitrate}: {error}"));
    }
    Err(failure)
}

#[cfg(test)]
mod tests {
    use super::{MS, Pace};
    use std::time::Duration;

    /// Feeds a second of 60 fps frames that each took `took` to decode and
    /// says whether the pace fell behind.
    fn falls_behind(took: Duration) -> bool {
        let mut pace = Pace::default();
        (0..60).any(|index| pace.behind(index * 1000 * MS / 60, took))
    }

    #[test]
    fn decoding_falls_behind_only_when_it_is_slower_than_the_video() {
        // 60 fps leaves 16.7 ms a frame; 90% of that is 15 ms.
        assert!(!falls_behind(Duration::from_millis(10)));
        assert!(!falls_behind(Duration::from_millis(14)));
        assert!(falls_behind(Duration::from_millis(16)));
        assert!(falls_behind(Duration::from_millis(40)));
    }
}
