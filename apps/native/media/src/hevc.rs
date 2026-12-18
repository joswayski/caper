//! HEVC through the vendored libde265 (LGPL-3.0): HEIC photo tiles, and
//! HEVC videos when Windows has no HEVC decoder of its own (or a 10-bit
//! file does not state its colour).

use std::ffi::{c_int, c_void};

use crate::picture::{Color, Frame, Layout, Plane};

#[allow(non_camel_case_types)]
type de265_error = c_int;
const DE265_OK: de265_error = 0;
const DE265_ERROR_IMAGE_BUFFER_FULL: de265_error = 9;
const DE265_ERROR_WAITING_FOR_INPUT_DATA: de265_error = 13;

#[repr(C)]
struct SecurityLimits {
    version: u8,
    max_image_size_pixels: u32,
    max_nal_size_bytes: u32,
    max_sei_messages: u32,
}

unsafe extern "C" {
    fn de265_new_decoder() -> *mut c_void;
    fn de265_free_decoder(decoder: *mut c_void) -> de265_error;
    fn de265_start_worker_threads(decoder: *mut c_void, threads: c_int) -> de265_error;
    fn de265_set_security_limits(decoder: *mut c_void, limits: *const SecurityLimits);
    fn de265_get_highest_TID(decoder: *mut c_void) -> c_int;
    fn de265_get_current_TID(decoder: *mut c_void) -> c_int;
    fn de265_change_framerate(decoder: *mut c_void, more_vs_less: c_int) -> c_int;
    fn de265_push_NAL(
        decoder: *mut c_void,
        data: *const c_void,
        length: c_int,
        pts: i64,
        user_data: *mut c_void,
    ) -> de265_error;
    fn de265_push_data(
        decoder: *mut c_void,
        data: *const c_void,
        length: c_int,
        pts: i64,
        user_data: *mut c_void,
    ) -> de265_error;
    fn de265_push_end_of_frame(decoder: *mut c_void);
    fn de265_flush_data(decoder: *mut c_void) -> de265_error;
    fn de265_decode(decoder: *mut c_void, more: *mut c_int) -> de265_error;
    fn de265_reset(decoder: *mut c_void);
    fn de265_get_next_picture(decoder: *mut c_void) -> *const c_void;
    fn de265_get_image_width(image: *const c_void, channel: c_int) -> c_int;
    fn de265_get_image_height(image: *const c_void, channel: c_int) -> c_int;
    fn de265_get_chroma_format(image: *const c_void) -> c_int;
    fn de265_get_bits_per_pixel(image: *const c_void, channel: c_int) -> c_int;
    fn de265_get_image_plane(image: *const c_void, channel: c_int, stride: *mut c_int)
    -> *const u8;
    fn de265_get_image_PTS(image: *const c_void) -> i64;
    fn de265_get_image_full_range_flag(image: *const c_void) -> c_int;
    fn de265_get_image_colour_primaries(image: *const c_void) -> c_int;
    fn de265_get_image_transfer_characteristics(image: *const c_void) -> c_int;
    fn de265_get_image_matrix_coefficients(image: *const c_void) -> c_int;
}

/// The `general_profile_idc` of the first SPS in Annex B parameter sets
/// (1 Main, 2 Main 10, 3 Main Still Picture), which says the bit depth
/// before anything is decoded.
pub fn profile(header: &[u8]) -> Option<u8> {
    let mut at = 0;
    while at + 3 <= header.len() {
        if header[at..at + 3] != [0, 0, 1] {
            at += 1;
            continue;
        }
        at += 3;
        // A two-byte NAL header (type 33 is an SPS), a byte of IDs and
        // flags, then profile space (2 bits), tier (1) and profile (5).
        if header.get(at).is_some_and(|byte| (byte >> 1) & 0x3f == 33) {
            return header.get(at + 3).map(|byte| byte & 0x1f);
        }
    }
    None
}

/// Pictures larger than this are refused (16384×16384).
const MAX_PIXELS: u32 = 16_384 * 16_384;

pub struct Hevc {
    decoder: *mut c_void,
}

// The decoder is used from one thread at a time.
unsafe impl Send for Hevc {}

impl Drop for Hevc {
    fn drop(&mut self) {
        // SAFETY: `decoder` came from `de265_new_decoder` and is freed once.
        unsafe { de265_free_decoder(self.decoder) };
    }
}

impl Hevc {
    /// `threads` worker threads (0: decode on the caller's thread).
    pub fn new(threads: usize) -> Option<Self> {
        // SAFETY: no arguments; null means failure.
        let decoder = unsafe { de265_new_decoder() };
        if decoder.is_null() {
            return None;
        }
        let limits = SecurityLimits {
            version: 1,
            max_image_size_pixels: MAX_PIXELS,
            max_nal_size_bytes: 256 * 1024 * 1024,
            max_sei_messages: 0,
        };
        // SAFETY: `decoder` is live and `limits` outlives the call (copied).
        unsafe {
            de265_set_security_limits(decoder, &limits);
            if threads > 0 {
                de265_start_worker_threads(decoder, threads.min(32) as c_int);
            }
        }
        Some(Self { decoder })
    }

    /// Stops decoding the stream's top temporal layer, if it has more than
    /// one: for a phone's 60 fps video that skips every other frame (the
    /// ones nothing else refers to), halving the work, and leaves an even
    /// 30 fps. Returns whether a layer was dropped.
    pub fn drop_top_layer(&mut self) -> bool {
        // SAFETY: `decoder` is live; called between decodes on its thread.
        unsafe {
            let top = de265_get_current_TID(self.decoder).min(de265_get_highest_TID(self.decoder));
            if top <= 0 {
                return false;
            }
            de265_change_framerate(self.decoder, -1);
        }
        true
    }

    /// Decodes the layer the last `drop_top_layer` dropped again.
    pub fn restore_top_layer(&mut self) {
        // SAFETY: `decoder` is live; called between decodes on its thread.
        unsafe { de265_change_framerate(self.decoder, 1) };
    }

    /// One NAL unit without a start code (HEIF and MP4 `hvcC` style).
    pub fn push_nal(&mut self, nal: &[u8], pts: i64) {
        if nal.len() < 2 || nal.len() > i32::MAX as usize {
            return;
        }
        // SAFETY: the pointer and length describe `nal`, which libde265 copies.
        unsafe {
            de265_push_NAL(
                self.decoder,
                nal.as_ptr().cast(),
                nal.len() as c_int,
                pts,
                std::ptr::null_mut(),
            );
        }
    }

    /// NAL units with 4-byte (or `size`-byte) big-endian length prefixes.
    pub fn push_length_prefixed(&mut self, data: &[u8], size: usize, pts: i64) {
        let mut at = 0;
        while at + size <= data.len() {
            let length = data[at..at + size]
                .iter()
                .fold(0_usize, |total, byte| (total << 8) | usize::from(*byte));
            at += size;
            let Some(nal) = data.get(at..at.saturating_add(length)) else {
                return;
            };
            self.push_nal(nal, pts);
            at += length;
        }
    }

    /// The pushed NAL units make one picture.
    pub fn end_frame(&mut self) {
        // SAFETY: `decoder` is live.
        unsafe { de265_push_end_of_frame(self.decoder) };
    }

    /// An Annex B access unit (start codes), as Media Foundation hands out.
    /// Not marked as a whole frame: libde265 flushes its reorder buffer
    /// whenever it runs out of marked input, which would hand pictures out
    /// in decode order. It finds each unit's end at the next one, or at
    /// [`Self::flush`].
    pub fn push_annex_b(&mut self, data: &[u8], pts: i64) {
        if data.is_empty() || data.len() > i32::MAX as usize {
            return;
        }
        // SAFETY: the pointer and length describe `data`, which libde265 copies.
        unsafe {
            de265_push_data(
                self.decoder,
                data.as_ptr().cast(),
                data.len() as c_int,
                pts,
                std::ptr::null_mut(),
            );
        }
    }

    /// No more input: the remaining pictures come out on the next decode.
    pub fn flush(&mut self) {
        // SAFETY: `decoder` is live.
        unsafe { de265_flush_data(self.decoder) };
    }

    /// Forget buffered input and references, for a seek.
    pub fn reset(&mut self) {
        // SAFETY: `decoder` is live.
        unsafe { de265_reset(self.decoder) };
    }

    /// Decodes what has been pushed, returning finished pictures in display
    /// order.
    pub fn decode(&mut self) -> Vec<Frame> {
        let mut frames = Vec::new();
        loop {
            let mut more: c_int = 0;
            // SAFETY: `decoder` is live and `more` is a valid out pointer.
            let error = unsafe { de265_decode(self.decoder, &mut more) };
            // SAFETY: `decoder` is live; the image stays valid until the next call.
            let image = unsafe { de265_get_next_picture(self.decoder) };
            if !image.is_null() {
                // SAFETY: `image` was just returned and no other call intervened.
                if let Some(frame) = unsafe { frame(image) } {
                    frames.push(frame);
                }
            }
            match error {
                DE265_OK if more != 0 => {}
                DE265_ERROR_IMAGE_BUFFER_FULL => {}
                DE265_ERROR_WAITING_FOR_INPUT_DATA | DE265_OK => break,
                // Damaged input: keep what decoded.
                _ if more != 0 && !image.is_null() => {}
                _ => break,
            }
        }
        frames
    }
}

/// Copies a libde265 picture.
///
/// # Safety
/// `image` must be a picture just returned by `de265_get_next_picture`.
unsafe fn frame(image: *const c_void) -> Option<Frame> {
    // SAFETY (all calls): `image` is valid per the contract.
    unsafe {
        let width = usize::try_from(de265_get_image_width(image, 0)).ok()?;
        let height = usize::try_from(de265_get_image_height(image, 0)).ok()?;
        let depth = u8::try_from(de265_get_bits_per_pixel(image, 0)).ok()?;
        if width == 0 || height == 0 || !(8..=16).contains(&depth) {
            return None;
        }
        let layout = match de265_get_chroma_format(image) {
            0 => Layout::Mono,
            1 => Layout::Yuv420,
            2 => Layout::Yuv422,
            _ => Layout::Yuv444,
        };
        let wide = depth > 8;
        let plane = |channel: c_int| -> Option<Plane<'_>> {
            if layout == Layout::Mono && channel > 0 {
                return Some(Plane {
                    data: &[],
                    stride: 0,
                    wide,
                });
            }
            let mut stride: c_int = 0;
            let data = de265_get_image_plane(image, channel, &mut stride);
            let rows = usize::try_from(de265_get_image_height(image, channel)).ok()?;
            let stride = usize::try_from(stride).ok()?;
            if data.is_null() || stride == 0 {
                return None;
            }
            Some(Plane {
                data: std::slice::from_raw_parts(data, stride * rows),
                stride,
                wide,
            })
        };
        let planes = [plane(0)?, plane(1)?, plane(2)?];
        let code = |value: c_int| u8::try_from(value).unwrap_or(2);
        let color = Color {
            primaries: code(de265_get_image_colour_primaries(image)),
            transfer: code(de265_get_image_transfer_characteristics(image)),
            matrix: code(de265_get_image_matrix_coefficients(image)),
            full_range: de265_get_image_full_range_flag(image) != 0,
        };
        let pts = de265_get_image_PTS(image);
        Some(Frame::from_planes(
            width, height, depth, layout, planes, color, pts,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::profile;

    #[test]
    fn reads_the_profile_from_parameter_sets() {
        // A VPS, then the SPS starts of a Main 10 iPhone-style clip and a
        // Main clip (high tier), as Media Foundation hands them over.
        let vps = [0, 0, 0, 1, 0x40, 0x01, 0x0c, 0x01];
        let main10 = [0, 0, 1, 0x42, 0x01, 0x01, 0x02, 0x20, 0x00];
        let main = [0, 0, 0, 1, 0x42, 0x01, 0x01, 0x21, 0x60];
        assert_eq!(profile(&[&vps[..], &main10].concat()), Some(2));
        assert_eq!(profile(&[&vps[..], &main].concat()), Some(1));
        assert_eq!(profile(&vps), None);
        assert_eq!(profile(&[0, 0, 1, 0x42, 0x01]), None);
    }
}
