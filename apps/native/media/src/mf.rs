//! Media Foundation (Windows): reading files and loopback URLs, decoding
//! what Windows decodes itself, and writing H.264/AAC MP4. AV1, and HEVC
//! where Windows has no HEVC decoder, are read compressed and decoded with
//! the bundled decoders, which also give their colour (HDR) from the
//! bitstream.

use std::collections::VecDeque;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, Interface};

use crate::picture::{Color, Frame};

pub type Result<T> = std::result::Result<T, String>;

fn fail(error: windows::core::Error) -> String {
    format!("{:#010x}", error.code().0)
}

/// [`fail`] naming the call that failed.
fn step(name: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |error| format!("{name}: {}", fail(error))
}

pub fn start() -> Result<()> {
    // SAFETY: called once on the main thread before any other call.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(fail)?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(fail)
    }
}

/// Joins another thread to the multithreaded apartment [`start`] made,
/// before it uses Media Foundation.
pub fn enter_thread() -> Result<()> {
    // SAFETY: no pointers; the apartment lasts until the thread exits.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(fail)
    }
}

fn attributes(count: u32) -> Result<IMFAttributes> {
    let mut attributes = None;
    // SAFETY: valid out pointer.
    unsafe { MFCreateAttributes(&mut attributes, count) }.map_err(fail)?;
    attributes.ok_or_else(|| "no attributes".into())
}

fn media_type(major: &GUID, subtype: &GUID) -> Result<IMFMediaType> {
    // SAFETY: plain attribute calls on a new object.
    unsafe {
        let kind = MFCreateMediaType().map_err(fail)?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, major).map_err(fail)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype).map_err(fail)?;
        Ok(kind)
    }
}

fn u32_of(kind: &IMFMediaType, key: &GUID) -> Option<u32> {
    // SAFETY: attribute read.
    unsafe { kind.GetUINT32(key) }.ok()
}

fn pair_of(kind: &IMFMediaType, key: &GUID) -> Option<(u32, u32)> {
    // SAFETY: attribute read.
    let value = unsafe { kind.GetUINT64(key) }.ok()?;
    Some(((value >> 32) as u32, value as u32))
}

fn blob_of(kind: &IMFMediaType, key: &GUID) -> Option<Vec<u8>> {
    // SAFETY: the buffer is sized from GetBlobSize.
    unsafe {
        let size = kind.GetBlobSize(key).ok()?;
        let mut blob = vec![0; size as usize];
        kind.GetBlob(key, &mut blob, None).ok()?;
        Some(blob)
    }
}

pub fn codec_name(subtype: &GUID) -> String {
    let known = [
        (MFVideoFormat_H264, "h264"),
        (MFVideoFormat_HEVC, "hevc"),
        (MFVideoFormat_HEVC_ES, "hevc"),
        (MFVideoFormat_AV1, "av1"),
        (MFVideoFormat_VP90, "vp9"),
        (MFVideoFormat_VP80, "vp8"),
        (MFVideoFormat_MP4V, "mpeg4"),
        (MFVideoFormat_MJPG, "mjpeg"),
        (MFAudioFormat_AAC, "aac"),
        (MFAudioFormat_MP3, "mp3"),
        (MFAudioFormat_Opus, "opus"),
        (MFAudioFormat_FLAC, "flac"),
        (MFAudioFormat_ALAC, "alac"),
        (MFAudioFormat_Vorbis, "vorbis"),
        (MFAudioFormat_Dolby_AC3, "ac3"),
        (MFAudioFormat_PCM, "pcm_s16le"),
        (MFAudioFormat_Float, "pcm_f32le"),
    ];
    known.iter().find(|(guid, _)| guid == subtype).map_or_else(
        || {
            String::from_utf8_lossy(&subtype.data1.to_le_bytes())
                .trim()
                .to_ascii_lowercase()
        },
        |(_, name)| (*name).to_owned(),
    )
}

#[derive(Clone)]
pub struct VideoTrack {
    pub index: u32,
    pub subtype: GUID,
    /// Coded size, before the track's rotation.
    pub width: u32,
    pub height: u32,
    /// Clockwise degrees that turn the frames upright.
    pub rotation: u16,
    pub fps: Option<f32>,
    pub bitrate: Option<u32>,
    pub header: Vec<u8>,
    /// The file's description of the track, with its colour when stated.
    pub native: IMFMediaType,
}

#[derive(Clone)]
pub struct AudioTrack {
    pub index: u32,
    pub native: IMFMediaType,
    pub subtype: GUID,
    pub channels: u32,
    pub rate: u32,
    pub bitrate: Option<u32>,
}

pub struct Source {
    reader: IMFSourceReader,
    pub video: Option<VideoTrack>,
    pub audio: Option<AudioTrack>,
    pub duration: Option<i64>,
    pub size: Option<u64>,
}

impl Source {
    /// A file path or a loopback `http://` URL (the app's media proxy).
    pub fn open(input: &str) -> Result<Self> {
        // SAFETY: Media Foundation calls with valid arguments.
        unsafe {
            let config = attributes(2)?;
            config
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(fail)?;
            let reader =
                MFCreateSourceReaderFromURL(&HSTRING::from(input), &config).map_err(fail)?;
            let mut video = None;
            let mut audio = None;
            for index in 0..64_u32 {
                let Ok(native) = reader.GetNativeMediaType(index, 0) else {
                    break;
                };
                let major = native.GetGUID(&MF_MT_MAJOR_TYPE).unwrap_or_default();
                let subtype = native.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
                let bitrate = u32_of(&native, &MF_MT_AVG_BITRATE).filter(|rate| *rate > 0);
                if major == MFMediaType_Video && video.is_none() {
                    let (width, height) = pair_of(&native, &MF_MT_FRAME_SIZE).unwrap_or((0, 0));
                    let fps = pair_of(&native, &MF_MT_FRAME_RATE)
                        .filter(|(num, den)| *num > 0 && *den > 0)
                        .map(|(num, den)| num as f32 / den as f32);
                    // The clockwise turn: 270 for a video FFmpeg tags
                    // `display_rotation 90` (a counter-clockwise quarter).
                    let rotation = u32_of(&native, &MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360;
                    video = Some(VideoTrack {
                        index,
                        subtype,
                        width,
                        height,
                        rotation: rotation as u16,
                        fps,
                        bitrate,
                        header: blob_of(&native, &MF_MT_MPEG_SEQUENCE_HEADER).unwrap_or_default(),
                        native,
                    });
                } else if major == MFMediaType_Audio && audio.is_none() {
                    audio = Some(AudioTrack {
                        index,
                        subtype,
                        channels: u32_of(&native, &MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2),
                        rate: u32_of(&native, &MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(48_000),
                        bitrate: bitrate.or_else(|| {
                            u32_of(&native, &MF_MT_AUDIO_AVG_BYTES_PER_SECOND)
                                .filter(|rate| *rate > 0 && subtype != MFAudioFormat_PCM)
                                .map(|rate| rate * 8)
                        }),
                        native,
                    });
                }
            }
            let source = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
            let duration = reader
                .GetPresentationAttribute(source, &MF_PD_DURATION)
                .ok()
                .and_then(|value| u64::try_from(&value).ok())
                .filter(|value| *value > 0)
                .map(|value| value as i64);
            let size = reader
                .GetPresentationAttribute(source, &MF_PD_TOTAL_FILE_SIZE)
                .ok()
                .and_then(|value| u64::try_from(&value).ok())
                .filter(|value| *value > 0);
            reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
                .map_err(fail)?;
            Ok(Self {
                reader,
                video,
                audio,
                duration,
                size,
            })
        }
    }

    fn select(&self, index: u32) -> Result<()> {
        // SAFETY: a stream index from this reader.
        unsafe { self.reader.SetStreamSelection(index, true) }.map_err(fail)
    }

    /// Jumps to the key frame at or before `time` (100 ns).
    pub fn seek(&self, time: i64) -> Result<()> {
        // SAFETY: GUID_NULL is the 100 ns time format.
        unsafe {
            self.reader
                .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(time.max(0)))
        }
        .map_err(fail)
    }

    /// The next sample of `index`: `Ok(None)` at the end.
    fn read(&self, index: u32) -> Result<Option<(i64, Option<IMFSample>, bool)>> {
        let (mut flags, mut time, mut sample) = (0_u32, 0_i64, None);
        // SAFETY: valid out pointers.
        unsafe {
            self.reader.ReadSample(
                index,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )
        }
        .map_err(fail)?;
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 && sample.is_none() {
            return Ok(None);
        }
        let changed = flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0;
        Ok(Some((time, sample, changed)))
    }

    /// Timestamps of the first `count` compressed video samples, sorted:
    /// the frame rate some containers (WebM) do not state correctly.
    pub fn measured_fps(&self, count: usize) -> Option<f32> {
        let video = self.video.as_ref()?;
        self.select(video.index).ok()?;
        let mut times = Vec::new();
        while times.len() < count {
            match self.read(video.index).ok()? {
                Some((time, Some(_), _)) => times.push(time),
                Some(_) => {}
                None => break,
            }
        }
        // The median gap: in decode order, B-frames leave some display
        // times out of the first samples, so their whole span reads slow.
        times.sort_unstable();
        let mut gaps: Vec<i64> = times
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .filter(|gap| *gap > 0)
            .collect();
        gaps.sort_unstable();
        let gap = *gaps.get(gaps.len() / 2)?;
        (gaps.len() >= 3).then(|| 1e7 / gap as f32)
    }
}

fn bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    // SAFETY: the buffer is locked while copied.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer().map_err(fail)?;
        let (mut data, mut length) = (std::ptr::null_mut(), 0_u32);
        buffer
            .Lock(&mut data, None, Some(&mut length))
            .map_err(fail)?;
        let copy = std::slice::from_raw_parts(data, length as usize).to_vec();
        let _ = buffer.Unlock();
        Ok(copy)
    }
}

enum Decoder {
    /// Media Foundation decodes to NV12, or P010 (`wide`) for 10-bit HEVC.
    Native {
        /// The decoder's colour as H.273 codes.
        color: Color,
        wide: bool,
        frame: (usize, usize),
        aperture: (usize, usize, usize, usize),
        stride: Option<usize>,
    },
    /// FFmpeg's decoders from caper-codecs.dll: HEVC, VP9 and VP8.
    Codecs(crate::codecs::Codecs),
    Hevc(crate::hevc::Hevc),
    Av1(crate::av1::Av1),
}

/// Decoded, upright-unaware frames of one video track, in display order.
pub struct VideoReader {
    source: Source,
    track: VideoTrack,
    decoder: Decoder,
    pending: VecDeque<Frame>,
    ended: bool,
    threads: usize,
    /// Where reading last started, to start again on another decoder.
    start: i64,
}

impl VideoReader {
    /// HEVC, VP9 and VP8 decode with FFmpeg's decoders (caper-codecs.dll),
    /// on the graphics card where it can. Without that DLL, Windows decodes
    /// them where its extensions are installed, and libde265 decodes other
    /// HEVC. Windows decodes H.264 and MPEG-4; rav1d decodes AV1. The
    /// bundled decoders read colour (HDR) from the bitstream.
    pub fn open(input: &str) -> Result<Self> {
        let source = Source::open(input)?;
        let track = source.video.clone().ok_or("no video")?;
        source.select(track.index)?;
        let threads = std::thread::available_parallelism().map_or(4, usize::from);
        let hevc = track.subtype == MFVideoFormat_HEVC || track.subtype == MFVideoFormat_HEVC_ES;
        let native = |format: &GUID, wide: bool| -> Result<Decoder> {
            let kind = media_type(&MFMediaType_Video, format)?;
            // SAFETY: a stream index from this reader.
            unsafe { source.reader.SetCurrentMediaType(track.index, None, &kind) }
                .map_err(|_| format!("no decoder for {}", codec_name(&track.subtype)))?;
            Ok(Decoder::Native {
                color: Color::default(),
                wide,
                frame: (0, 0),
                aperture: (0, 0, 0, 0),
                stride: None,
            })
        };
        let codecs = codecs_name(&track.subtype)
            .and_then(|name| crate::codecs::Codecs::new(name, &track.header, threads, true));
        let decoder = if let Some(codecs) = codecs {
            Decoder::Codecs(codecs)
        } else if hevc {
            // Main 10 decodes to P010. Its colour must come from the file
            // (HDR needs tone mapping); without it, libde265 reads it from
            // the bitstream.
            let wide = crate::hevc::profile(&track.header) == Some(2);
            let stated = u32_of(&track.native, &MF_MT_TRANSFER_FUNCTION)
                .is_some_and(|value| value != MFVideoTransFunc_Unknown.0 as u32);
            match (!wide || stated).then(|| {
                native(
                    if wide {
                        &MFVideoFormat_P010
                    } else {
                        &MFVideoFormat_NV12
                    },
                    wide,
                )
            }) {
                Some(Ok(decoder)) => decoder,
                _ => Decoder::Hevc(crate::hevc::Hevc::new(threads).ok_or("HEVC decoder")?),
            }
        } else if track.subtype == MFVideoFormat_AV1 {
            Decoder::Av1(crate::av1::Av1::new(threads).ok_or("AV1 decoder")?)
        } else {
            native(&MFVideoFormat_NV12, false)?
        };
        let mut reader = Self {
            source,
            track,
            decoder,
            pending: VecDeque::new(),
            ended: false,
            threads,
            start: 0,
        };
        reader.refresh_type();
        reader.prime();
        Ok(reader)
    }

    pub fn track(&self) -> &VideoTrack {
        &self.track
    }

    /// Decodes fewer frames from here on, when the decoder can: HEVC skips
    /// the stream's top temporal layer. Returns whether it did.
    pub fn lighten(&mut self) -> bool {
        match &mut self.decoder {
            Decoder::Codecs(codecs) => codecs.skip_top_layer(true),
            Decoder::Hevc(hevc) => hevc.drop_top_layer(),
            _ => false,
        }
    }

    /// Pictures the graphics card decodes come out at `width`×`height`, when
    /// smaller: shrunk on the card, so a 4K picture is never copied whole.
    pub fn shrink_to(&mut self, width: usize, height: usize) {
        if let Decoder::Codecs(codecs) = &mut self.decoder {
            codecs.shrink_to(width, height);
        }
    }

    /// Undoes one successful `lighten`.
    pub fn restore(&mut self) {
        match &mut self.decoder {
            Decoder::Codecs(codecs) => {
                codecs.skip_top_layer(false);
            }
            Decoder::Hevc(hevc) => hevc.restore_top_layer(),
            _ => {}
        }
    }

    pub fn decoder_name(&self) -> &'static str {
        match &self.decoder {
            Decoder::Native { .. } => "windows",
            Decoder::Codecs(codecs) if codecs.hardware() == Some(true) => "ffmpeg-gpu",
            Decoder::Codecs(_) => "ffmpeg",
            Decoder::Hevc(_) => "libde265",
            Decoder::Av1(_) => "rav1d",
        }
    }

    /// Parameter sets from the container go in before the first sample.
    fn prime(&mut self) {
        let header = self.track.header.clone();
        match &mut self.decoder {
            Decoder::Hevc(hevc) if !header.is_empty() => hevc.push_annex_b(&header, 0),
            _ => {}
        }
    }

    fn refresh_type(&mut self) {
        let Decoder::Native {
            color,
            wide,
            frame,
            aperture,
            stride,
        } = &mut self.decoder
        else {
            return;
        };
        // SAFETY: a stream index from this reader.
        let Ok(current) = (unsafe { self.source.reader.GetCurrentMediaType(self.track.index) })
        else {
            return;
        };
        let (width, height) = pair_of(&current, &MF_MT_FRAME_SIZE).unwrap_or((0, 0));
        *frame = (width as usize, height as usize);
        // The decoder's type, else the file's.
        let read = |key: &GUID| {
            u32_of(&current, key)
                .or_else(|| u32_of(&self.track.native, key))
                .map(|value| value as i32)
        };
        *color = Color {
            primaries: match read(&MF_MT_VIDEO_PRIMARIES) {
                Some(value) if value == MFVideoPrimaries_BT2020.0 => 9,
                // Windows has one P3 code for DCI-P3 and Display P3.
                Some(value) if value == MFVideoPrimaries_DCI_P3.0 => 12,
                _ => 1,
            },
            transfer: match read(&MF_MT_TRANSFER_FUNCTION) {
                Some(value) if value == MFVideoTransFunc_2084.0 => crate::picture::PQ,
                Some(value) if value == MFVideoTransFunc_HLG.0 => crate::picture::HLG,
                _ => 1,
            },
            // Unstated: BT.709 for HD, BT.601 for SD, as players assume.
            matrix: match read(&MF_MT_YUV_MATRIX) {
                Some(value) if value == MFVideoTransferMatrix_BT601.0 => 6,
                Some(value) if value == MFVideoTransferMatrix_BT709.0 => 1,
                Some(value)
                    if value == MFVideoTransferMatrix_BT2020_10.0
                        || value == MFVideoTransferMatrix_BT2020_12.0 =>
                {
                    9
                }
                _ if height > 576 => 1,
                _ => 6,
            },
            full_range: read(&MF_MT_VIDEO_NOMINAL_RANGE) == Some(MFNominalRange_0_255.0),
        };
        let bytes = if *wide { 2 } else { 1 };
        *stride = u32_of(&current, &MF_MT_DEFAULT_STRIDE)
            .map(|stride| (stride as i32).unsigned_abs() as usize)
            .or(Some(width as usize * bytes));
        *aperture = (0, 0, width as usize, height as usize);
        for key in [MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_GEOMETRIC_APERTURE] {
            if let Some(area) = blob_of(&current, &key).filter(|area| area.len() >= 16) {
                let x = i16::from_le_bytes([area[2], area[3]]).max(0) as usize;
                let y = i16::from_le_bytes([area[6], area[7]]).max(0) as usize;
                let w = i32::from_le_bytes(area[8..12].try_into().unwrap()).max(0) as usize;
                let h = i32::from_le_bytes(area[12..16].try_into().unwrap()).max(0) as usize;
                if w > 0 && h > 0 && x + w <= width as usize && y + h <= height as usize {
                    *aperture = (x, y, w, h);
                    break;
                }
            }
        }
    }

    pub fn seek(&mut self, time: i64) -> Result<()> {
        self.source.seek(time)?;
        self.start = time;
        self.pending.clear();
        self.ended = false;
        match &mut self.decoder {
            Decoder::Codecs(codecs) => codecs.reset(),
            Decoder::Hevc(hevc) => hevc.reset(),
            Decoder::Av1(av1) => av1.reset(),
            Decoder::Native { .. } => {}
        }
        self.prime();
        Ok(())
    }

    /// The next frame, `None` at the end.
    pub fn next(&mut self) -> Result<Option<Frame>> {
        loop {
            if let Some(frame) = self.pending.pop_front() {
                return Ok(Some(frame));
            }
            if self.ended {
                return Ok(None);
            }
            let Some((time, sample, changed)) = self.source.read(self.track.index)? else {
                self.ended = true;
                match &mut self.decoder {
                    Decoder::Hevc(hevc) => {
                        hevc.flush();
                        self.pending.extend(hevc.decode());
                    }
                    Decoder::Av1(av1) => self.pending.extend(av1.finish()),
                    Decoder::Codecs(codecs) => self.pending.extend(codecs.flush()),
                    Decoder::Native { .. } => {}
                }
                continue;
            };
            if changed {
                self.refresh_type();
            }
            let Some(sample) = sample else { continue };
            match &mut self.decoder {
                Decoder::Codecs(codecs) => {
                    let frames = codecs.push(&bytes(&sample)?, time);
                    if codecs.gpu && codecs.hardware() == Some(false) {
                        // The graphics card cannot decode this stream: every
                        // core instead, from where reading started.
                        let name = codecs_name(&self.track.subtype).ok_or("codec")?;
                        let software = crate::codecs::Codecs::new(
                            name,
                            &self.track.header,
                            self.threads,
                            false,
                        )
                        .ok_or("decoder")?;
                        self.decoder = Decoder::Codecs(software);
                        self.source.seek(self.start)?;
                        self.pending.clear();
                        continue;
                    }
                    self.pending.extend(frames);
                }
                Decoder::Hevc(hevc) => {
                    hevc.push_annex_b(&bytes(&sample)?, time);
                    self.pending.extend(hevc.decode());
                }
                Decoder::Av1(av1) => {
                    let data = bytes(&sample)?;
                    self.pending.extend(av1.decode(&data, time));
                }
                Decoder::Native { .. } => {
                    if let Some(frame) = self.native_frame(&sample, time)? {
                        self.pending.push_back(frame);
                    }
                }
            }
        }
    }

    fn native_frame(&self, sample: &IMFSample, time: i64) -> Result<Option<Frame>> {
        let Decoder::Native {
            color,
            wide,
            frame: (width, height),
            aperture: (left, top, visible_width, visible_height),
            stride,
        } = self.decoder
        else {
            return Ok(None);
        };
        if width == 0 || height == 0 {
            return Ok(None);
        }
        // SAFETY: the buffer stays locked while its planes are read.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().map_err(fail)?;
            let (data, pitch, locked2d) = if let Ok(planar) = buffer.cast::<IMF2DBuffer>() {
                let (mut line, mut pitch) = (std::ptr::null_mut(), 0_i32);
                planar.Lock2D(&mut line, &mut pitch).map_err(fail)?;
                (line, pitch.unsigned_abs() as usize, Some(planar))
            } else {
                let mut data = std::ptr::null_mut();
                buffer.Lock(&mut data, None, None).map_err(fail)?;
                (data, stride.unwrap_or(width), None)
            };
            let luma = std::slice::from_raw_parts(data, pitch * height);
            let chroma =
                std::slice::from_raw_parts(data.add(pitch * height), pitch * height.div_ceil(2));
            let decoded =
                Frame::from_semi_planar(width, height, wide, luma, chroma, [pitch; 2], color, time);
            match locked2d {
                Some(planar) => {
                    let _ = planar.Unlock2D();
                }
                None => {
                    let _ = buffer.Unlock();
                }
            }
            Ok(decoded.map(|frame| frame.crop(left, top, visible_width, visible_height)))
        }
    }
}

/// The caper-codecs.dll decoder for a Media Foundation subtype.
fn codecs_name(subtype: &GUID) -> Option<&'static str> {
    if *subtype == MFVideoFormat_HEVC || *subtype == MFVideoFormat_HEVC_ES {
        Some("hevc")
    } else if *subtype == MFVideoFormat_VP90 {
        Some("vp9")
    } else if *subtype == MFVideoFormat_VP80 {
        Some("vp8")
    } else {
        None
    }
}

/// Interleaved float PCM of the first audio track.
pub struct AudioReader {
    source: Source,
    index: u32,
    pub rate: u32,
    pub channels: usize,
}

impl AudioReader {
    pub fn open(input: &str) -> Result<Self> {
        let source = Source::open(input)?;
        let track = source.audio.clone().ok_or("no audio")?;
        source.select(track.index)?;
        let kind = media_type(&MFMediaType_Audio, &MFAudioFormat_Float)?;
        // SAFETY: a stream index from this reader.
        unsafe { source.reader.SetCurrentMediaType(track.index, None, &kind) }.map_err(fail)?;
        // SAFETY: as above.
        let current = unsafe { source.reader.GetCurrentMediaType(track.index) }.map_err(fail)?;
        Ok(Self {
            index: track.index,
            rate: u32_of(&current, &MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(track.rate),
            channels: u32_of(&current, &MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(track.channels)
                as usize,
            source,
        })
    }

    pub fn seek(&self, time: i64) -> Result<()> {
        self.source.seek(time)
    }

    /// The next chunk and its start time (100 ns); `None` at the end.
    pub fn next(&self) -> Result<Option<(i64, Vec<f32>)>> {
        loop {
            let Some((time, sample, _)) = self.source.read(self.index)? else {
                return Ok(None);
            };
            let Some(sample) = sample else { continue };
            let data = bytes(&sample)?;
            let samples = data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| f32::from_le_bytes(*chunk))
                .collect();
            return Ok(Some((time, samples)));
        }
    }
}

/// AAC bitrates to try for `bitrate` (bits per second): itself, then the
/// nearest that Windows' encoder documents (96, 128, 160 or 192 kb/s).
pub fn aac_bitrates(bitrate: u32) -> Vec<u32> {
    let nearest = [96_000, 128_000, 160_000, 192_000]
        .into_iter()
        .min_by_key(|rate: &u32| rate.abs_diff(bitrate))
        .unwrap_or(128_000);
    let mut rates = vec![bitrate];
    if nearest != bitrate {
        rates.push(nearest);
    }
    rates
}

pub enum AudioOut {
    None,
    /// Compressed AAC copied as it is.
    Copy(IMFMediaType),
    /// PCM encoded to AAC: rate, channels, bits per second.
    Encode {
        rate: u32,
        channels: u32,
        bitrate: u32,
    },
}

/// An MP4 being written. Each attempt writes its own part file, moved onto
/// the output only when finished, so a failed attempt never leaves a partial
/// output behind or collides with the next one.
pub struct Writer {
    writer: IMFSinkWriter,
    /// Closed once the sink shuts down, so the part file can be moved.
    file: IMFByteStream,
    video: Option<u32>,
    audio: Option<u32>,
    pub audio_copied: bool,
    part: std::path::PathBuf,
    target: std::path::PathBuf,
    /// Whether [`Self::write_video`] still waits for a backlog to clear.
    paced: std::cell::Cell<bool>,
}

pub struct VideoOut {
    pub width: u32,
    pub height: u32,
    /// Frame rate as a fraction.
    pub rate: (u32, u32),
    pub bitrate: u32,
}

impl Writer {
    pub fn create(path: &str, video: Option<&VideoOut>, audio: AudioOut) -> Result<Self> {
        // SAFETY: Media Foundation calls with valid arguments.
        unsafe {
            let config = attributes(4)?;
            config
                .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                .map_err(fail)?;
            config
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(fail)?;
            config
                .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
                .map_err(fail)?;
            static ATTEMPT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let attempt = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let part =
                std::path::PathBuf::from(format!("{path}.{}-{attempt}.part", std::process::id()));
            let file = MFCreateFile(
                MF_ACCESSMODE_READWRITE,
                MF_OPENMODE_DELETE_IF_EXIST,
                MF_FILEFLAGS_NONE,
                &HSTRING::from(part.as_os_str()),
            )
            .map_err(step("create file"))?;
            let writer =
                match MFCreateSinkWriterFromURL(&HSTRING::from(part.as_os_str()), &file, &config) {
                    Ok(writer) => writer,
                    Err(error) => {
                        let _ = file.Close();
                        let _ = std::fs::remove_file(&part);
                        return Err(step("create writer")(error));
                    }
                };
            // Dropped on any failure below: shuts down and removes the part.
            let mut created = Self {
                writer,
                file,
                video: None,
                audio: None,
                audio_copied: false,
                part,
                target: path.into(),
                paced: std::cell::Cell::new(true),
            };
            if let Some(video) = video {
                created.video = Some(created.add_video(video)?);
            }
            match audio {
                AudioOut::None => {}
                AudioOut::Copy(native) => {
                    if let Ok(index) = created.writer.AddStream(&native) {
                        if created
                            .writer
                            .SetInputMediaType(index, &native, None)
                            .is_ok()
                        {
                            created.audio = Some(index);
                            created.audio_copied = true;
                        } else {
                            return Err("copy".into());
                        }
                    } else {
                        return Err("copy".into());
                    }
                }
                AudioOut::Encode {
                    rate,
                    channels,
                    bitrate,
                } => created.audio = Some(created.add_aac(rate, channels, bitrate)?),
            }
            created
                .writer
                .BeginWriting()
                .map_err(step("begin writing"))?;
            Ok(created)
        }
    }

    fn add_video(&self, video: &VideoOut) -> Result<u32> {
        let size = (u64::from(video.width) << 32) | u64::from(video.height);
        let rate = (u64::from(video.rate.0) << 32) | u64::from(video.rate.1);
        // SAFETY: Media Foundation calls with valid arguments.
        unsafe {
            let output = media_type(&MFMediaType_Video, &MFVideoFormat_H264)?;
            let input = media_type(&MFMediaType_Video, &MFVideoFormat_NV12)?;
            for kind in [&output, &input] {
                kind.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(fail)?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(fail)?;
                kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)
                    .map_err(fail)?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                    .map_err(fail)?;
                // SDR BT.709, limited range, as the frames are written.
                kind.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)
                    .map_err(fail)?;
                kind.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)
                    .map_err(fail)?;
                kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)
                    .map_err(fail)?;
                kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
                    .map_err(fail)?;
            }
            output
                .SetUINT32(&MF_MT_AVG_BITRATE, video.bitrate)
                .map_err(fail)?;
            // High profile: Baseline looks worse at the same bitrate.
            output
                .SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)
                .map_err(fail)?;
            let index = self
                .writer
                .AddStream(&output)
                .map_err(step("H.264 stream"))?;
            // Unconstrained VBR at the mean bitrate, peaks up to 1.5×, as
            // FFmpeg's h264_mf `u_vbr` with `-maxrate` did.
            let encoding = attributes(5)?;
            encoding
                .SetUINT32(
                    &CODECAPI_AVEncCommonRateControlMode,
                    eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32,
                )
                .map_err(fail)?;
            encoding
                .SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, video.bitrate)
                .map_err(fail)?;
            encoding
                .SetUINT32(&CODECAPI_AVEncCommonMaxBitRate, video.bitrate / 2 * 3)
                .map_err(fail)?;
            // As h264_mf's `-bufsize` (twice the bitrate) and its B-frame
            // count (none): with B-frames, Windows' encoder misses the
            // bitrate in unconstrained VBR.
            encoding
                .SetUINT32(&CODECAPI_AVEncCommonBufferSize, video.bitrate * 2)
                .map_err(fail)?;
            encoding
                .SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)
                .map_err(fail)?;
            self.writer
                .SetInputMediaType(index, &input, &encoding)
                .map_err(step("H.264 encoder"))?;
            Ok(index)
        }
    }

    fn add_aac(&self, rate: u32, channels: u32, bitrate: u32) -> Result<u32> {
        let bytes_per_second = bitrate / 8;
        // SAFETY: Media Foundation calls with valid arguments.
        unsafe {
            let output = media_type(&MFMediaType_Audio, &MFAudioFormat_AAC)?;
            let input = media_type(&MFMediaType_Audio, &MFAudioFormat_PCM)?;
            for kind in [&output, &input] {
                kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
                    .map_err(fail)?;
                kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)
                    .map_err(fail)?;
                kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)
                    .map_err(fail)?;
            }
            output
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second)
                .map_err(fail)?;
            output.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(fail)?;
            input
                .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)
                .map_err(fail)?;
            input
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * channels * 2)
                .map_err(fail)?;
            let index = self.writer.AddStream(&output).map_err(step("AAC stream"))?;
            self.writer
                .SetInputMediaType(index, &input, None)
                .map_err(step("AAC encoder"))?;
            Ok(index)
        }
    }

    fn write(&self, index: u32, data: &[u8], time: i64, duration: i64) -> Result<()> {
        // SAFETY: the buffer is locked while filled.
        unsafe {
            let buffer = MFCreateMemoryBuffer(data.len() as u32).map_err(fail)?;
            let mut target = std::ptr::null_mut();
            buffer.Lock(&mut target, None, None).map_err(fail)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
            buffer.Unlock().map_err(fail)?;
            buffer.SetCurrentLength(data.len() as u32).map_err(fail)?;
            let sample = MFCreateSample().map_err(fail)?;
            sample.AddBuffer(&buffer).map_err(fail)?;
            sample.SetSampleTime(time).map_err(fail)?;
            sample.SetSampleDuration(duration.max(1)).map_err(fail)?;
            self.writer
                .WriteSample(index, &sample)
                .map_err(step("write sample"))
        }
    }

    pub fn write_video(&self, nv12: &[u8], time: i64, duration: i64) -> Result<()> {
        let stream = self.video.ok_or("no video")?;
        self.write(stream, nv12, time, duration)?;
        self.pace(stream);
        Ok(())
    }

    /// Waits while the encoder is more than a few frames behind. Throttling
    /// is off, so the writer queues whatever it is handed, and frames that
    /// arrive faster than it encodes would otherwise pile up in memory. If
    /// the encoder makes no progress for a second (its counts may not be
    /// kept), pacing stops rather than slowing every frame.
    fn pace(&self, stream: u32) {
        const BACKLOG: u64 = 8;
        let mut last = None;
        let mut stalled = std::time::Instant::now();
        while self.paced.get() {
            let mut stats = MF_SINK_WRITER_STATISTICS {
                cb: std::mem::size_of::<MF_SINK_WRITER_STATISTICS>() as u32,
                ..Default::default()
            };
            // SAFETY: a valid out pointer, its size in `cb`.
            if unsafe { self.writer.GetStatistics(stream, &mut stats) }.is_err() {
                self.paced.set(false);
                return;
            }
            let encoded = stats.qwNumSamplesEncoded;
            if stats.qwNumSamplesReceived.saturating_sub(encoded) <= BACKLOG {
                return;
            }
            if last != Some(encoded) {
                last = Some(encoded);
                stalled = std::time::Instant::now();
            } else if stalled.elapsed() > std::time::Duration::from_secs(1) {
                self.paced.set(false);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    pub fn write_pcm(&self, pcm: &[i16], time: i64, duration: i64) -> Result<()> {
        let data: Vec<u8> = pcm.iter().flat_map(|value| value.to_le_bytes()).collect();
        self.write(self.audio.ok_or("no audio")?, &data, time, duration)
    }

    /// A compressed sample copied from `source`'s audio track.
    pub fn copy_audio(&self, sample: &[u8], time: i64, duration: i64) -> Result<()> {
        self.write(self.audio.ok_or("no audio")?, sample, time, duration)
    }

    /// Writes the index and moves the file onto the output.
    pub fn finish(self) -> Result<()> {
        // SAFETY: the writer has begun writing.
        unsafe { self.writer.Finalize() }.map_err(step("finalize"))?;
        self.shut_down();
        // The index first, for streaming; failing that, the file as it is.
        // Over an output the caller holds open (with sharing), renaming can
        // fail where writing into it works.
        if crate::mp4::faststart(&self.part, &self.target).is_err()
            && std::fs::rename(&self.part, &self.target).is_err()
        {
            let copied = std::fs::File::open(&self.part).and_then(|mut part| {
                std::io::copy(&mut part, &mut std::fs::File::create(&self.target)?)
            });
            copied.map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Closes the file: the sink holds it until it shuts down.
    fn shut_down(&self) {
        // SAFETY: an out pointer for one interface, adopted below.
        unsafe {
            let mut sink = std::ptr::null_mut();
            if self
                .writer
                .GetServiceForStream(
                    MF_SINK_WRITER_MEDIASINK.0,
                    &GUID::zeroed(),
                    &IMFMediaSink::IID,
                    &mut sink,
                )
                .is_ok()
                && !sink.is_null()
            {
                let _ = IMFMediaSink::from_raw(sink).Shutdown();
            }
            // Then the file itself; closing twice is harmless.
            let _ = self.file.Close();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Finished: already shut down and moved, so this finds nothing.
        self.shut_down();
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Compressed samples of the first audio track, with their durations.
pub struct CompressedAudio {
    source: Source,
    index: u32,
    held: Option<(i64, i64, Vec<u8>)>,
}

impl CompressedAudio {
    pub fn open(input: &str) -> Result<Self> {
        let source = Source::open(input)?;
        let index = source.audio.as_ref().ok_or("no audio")?.index;
        source.select(index)?;
        Ok(Self {
            source,
            index,
            held: None,
        })
    }

    fn read(&self) -> Result<Option<(i64, i64, Vec<u8>)>> {
        loop {
            let Some((time, sample, _)) = self.source.read(self.index)? else {
                return Ok(None);
            };
            let Some(sample) = sample else { continue };
            // SAFETY: attribute read on a live sample.
            let duration = unsafe { sample.GetSampleDuration() }.unwrap_or(0);
            return Ok(Some((time, duration, bytes(&sample)?)));
        }
    }

    /// The next sample's time, without taking it.
    pub fn peek_time(&mut self) -> Option<i64> {
        if self.held.is_none() {
            self.held = self.read().ok().flatten();
        }
        self.held.as_ref().map(|(time, ..)| *time)
    }

    pub fn next(&mut self) -> Result<Option<(i64, i64, Vec<u8>)>> {
        match self.held.take() {
            Some(held) => Ok(Some(held)),
            None => self.read(),
        }
    }
}
