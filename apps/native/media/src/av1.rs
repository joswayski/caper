//! AV1 through rav1d (the Rust port of dav1d, BSD-2-Clause) and its
//! dav1d-compatible API: AVIF photos, and AV1 videos, which Windows decodes
//! only with an optional Store extension.

use std::mem::MaybeUninit;
use std::ptr::NonNull;

use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_flush,
    dav1d_get_picture, dav1d_open, dav1d_picture_unref, dav1d_send_data,
};

use crate::picture::{Color, Frame, Layout, Plane};

/// dav1d's "try again" (-EAGAIN): it needs more input, or has no picture yet.
const AGAIN: i32 = -11;
/// Pictures larger than this are refused (16384×16384).
const MAX_PIXELS: u32 = 16_384 * 16_384;

pub struct Av1 {
    context: Option<Dav1dContext>,
}

// The decoder is used from one thread at a time.
unsafe impl Send for Av1 {}

impl Drop for Av1 {
    fn drop(&mut self) {
        // SAFETY: `context` came from `dav1d_open` and is closed once.
        unsafe { dav1d_close(Some(NonNull::from(&mut self.context))) };
    }
}

impl Av1 {
    /// `threads` decoding threads (0: as many as the machine has).
    pub fn new(threads: usize) -> Option<Self> {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        // SAFETY: `dav1d_default_settings` fully writes `settings`.
        let mut settings = unsafe {
            dav1d_default_settings(NonNull::new(settings.as_mut_ptr())?);
            settings.assume_init()
        };
        settings.n_threads = threads.min(256) as i32;
        // Stills and the player want each frame as soon as it decodes.
        settings.max_frame_delay = 1;
        settings.frame_size_limit = MAX_PIXELS;
        let mut context = None;
        // SAFETY: both pointers are valid for the call.
        let result = unsafe {
            dav1d_open(
                Some(NonNull::from(&mut context)),
                Some(NonNull::from(&mut settings)),
            )
        };
        (result.0 == 0 && context.is_some()).then_some(Self { context })
    }

    /// One temporal unit (an AVIF item, or one sample of an AV1 track),
    /// then whatever pictures are ready.
    pub fn decode(&mut self, unit: &[u8], pts: i64) -> Vec<Frame> {
        let mut frames = Vec::new();
        if unit.is_empty() {
            return frames;
        }
        let mut data = Dav1dData::default();
        // SAFETY: `data` is valid to write; the returned buffer has `unit.len()` bytes.
        let buffer = unsafe { dav1d_data_create(Some(NonNull::from(&mut data)), unit.len()) };
        if buffer.is_null() {
            return frames;
        }
        // SAFETY: `buffer` was just allocated with room for `unit`.
        unsafe { std::ptr::copy_nonoverlapping(unit.as_ptr(), buffer, unit.len()) };
        data.m.timestamp = pts;
        while data.sz > 0 {
            // SAFETY: the context is open and `data` is a live buffer.
            let sent = unsafe { dav1d_send_data(self.context, Some(NonNull::from(&mut data))) };
            if sent.0 != 0 && sent.0 != AGAIN {
                break;
            }
            let drained = self.drain(&mut frames);
            if sent.0 == AGAIN && !drained {
                break;
            }
        }
        if data.sz > 0 {
            // SAFETY: `data` is still referenced and released once.
            unsafe { dav1d_data_unref(Some(NonNull::from(&mut data))) };
        }
        self.drain(&mut frames);
        frames
    }

    /// No more input: the pictures still inside come out.
    pub fn finish(&mut self) -> Vec<Frame> {
        let mut frames = Vec::new();
        while self.drain(&mut frames) {}
        frames
    }

    /// Forget buffered input and references, for a seek.
    pub fn reset(&mut self) {
        if let Some(context) = self.context {
            // SAFETY: the context is open.
            unsafe { dav1d_flush(context) };
        }
    }

    /// Takes every ready picture; true when it took any.
    fn drain(&mut self, frames: &mut Vec<Frame>) -> bool {
        let mut took = false;
        loop {
            let mut picture = Dav1dPicture::default();
            // SAFETY: the context is open and `picture` is valid to write.
            let result =
                unsafe { dav1d_get_picture(self.context, Some(NonNull::from(&mut picture))) };
            if result.0 != 0 {
                return took;
            }
            took = true;
            // SAFETY: `picture` was just filled by dav1d.
            if let Some(frame) = unsafe { frame(&picture) } {
                frames.push(frame);
            }
            // SAFETY: `picture` holds references released once here.
            unsafe { dav1d_picture_unref(Some(NonNull::from(&mut picture))) };
        }
    }
}

/// Copies a dav1d picture.
///
/// # Safety
/// `picture` must have been filled by `dav1d_get_picture` and not released.
unsafe fn frame(picture: &Dav1dPicture) -> Option<Frame> {
    let width = usize::try_from(picture.p.w).ok()?;
    let height = usize::try_from(picture.p.h).ok()?;
    let depth = u8::try_from(picture.p.bpc).ok()?;
    if width == 0 || height == 0 || !(8..=16).contains(&depth) {
        return None;
    }
    let layout = match picture.p.layout {
        DAV1D_PIXEL_LAYOUT_I400 => Layout::Mono,
        DAV1D_PIXEL_LAYOUT_I420 => Layout::Yuv420,
        DAV1D_PIXEL_LAYOUT_I422 => Layout::Yuv422,
        _ => Layout::Yuv444,
    };
    let chroma_rows = match layout {
        Layout::Yuv420 => height.div_ceil(2),
        Layout::Mono => 0,
        _ => height,
    };
    let wide = depth > 8;
    let plane = |index: usize, stride: isize, rows: usize| -> Option<Plane<'_>> {
        if rows == 0 {
            return Some(Plane {
                data: &[],
                stride: 0,
                wide,
            });
        }
        let pointer = picture.data[index]?;
        let stride = usize::try_from(stride).ok().filter(|stride| *stride > 0)?;
        // SAFETY: dav1d's planes hold `rows` rows of `stride` bytes.
        let data =
            unsafe { std::slice::from_raw_parts(pointer.as_ptr().cast::<u8>(), stride * rows) };
        Some(Plane { data, stride, wide })
    };
    let planes = [
        plane(0, picture.stride[0], height)?,
        plane(1, picture.stride[1], chroma_rows)?,
        plane(2, picture.stride[1], chroma_rows)?,
    ];
    // SAFETY: a returned picture carries its sequence header.
    let header = unsafe { picture.seq_hdr?.as_ref() };
    let code = |value: u32| u8::try_from(value).unwrap_or(2);
    let color = Color {
        primaries: code(header.pri),
        transfer: code(header.trc),
        matrix: code(header.mtrx),
        full_range: header.color_range != 0,
    };
    Some(Frame::from_planes(
        width,
        height,
        depth,
        layout,
        planes,
        color,
        picture.m.timestamp,
    ))
}
