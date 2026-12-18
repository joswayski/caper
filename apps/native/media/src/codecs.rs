//! FFmpeg's HEVC, VP9 and VP8 decoders from `caper-codecs.dll`, loaded at
//! run time from beside the helper. The DLL (LGPL-2.1-or-later, built by
//! joswayski/ffmpeg-desktop from its `codecs/caper_codecs.c`) decodes on
//! the graphics card through Direct3D 11 where it can, and on every core
//! otherwise. Without it, Windows' own decoders and libde265 take over.

use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::OnceLock;

use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{HSTRING, PCSTR};

use crate::picture::{Color, Frame, Layout, Plane};

/// The DLL's `CAPER_CODECS_API`.
const VERSION: c_int = 1;

#[repr(C)]
struct CaperFrame {
    width: i32,
    height: i32,
    depth: i32,
    layout: i32,
    semi_planar: i32,
    bytes: i32,
    strides: [i32; 3],
    planes: [*const u8; 3],
    pts: i64,
    full_range: i32,
    primaries: i32,
    transfer: i32,
    matrix: i32,
    hardware: i32,
}

type Open = unsafe extern "C" fn(*const c_char, *const u8, c_int, c_int, c_int) -> *mut c_void;
type Send = unsafe extern "C" fn(*mut c_void, *const u8, c_int, i64) -> c_int;
type Receive = unsafe extern "C" fn(*mut c_void, *mut CaperFrame) -> c_int;
type Flag = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type Query = unsafe extern "C" fn(*mut c_void) -> c_int;
type Action = unsafe extern "C" fn(*mut c_void);
type Version = unsafe extern "C" fn() -> c_int;
type Size = unsafe extern "C" fn(*mut c_void, c_int, c_int);
/// What GetProcAddress returns.
type Raw = unsafe extern "system" fn() -> isize;

struct Api {
    open: Open,
    send: Send,
    receive: Receive,
    skip_top_layer: Flag,
    hardware: Query,
    reset: Action,
    close: Action,
    /// Added after version 1 (release r4); absent from older DLLs.
    set_output: Option<Size>,
}

/// The DLL's functions, once loaded; `None` when it is missing or another
/// version.
fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let path = std::env::current_exe()
            .ok()?
            .parent()?
            .join("caper-codecs.dll");
        // SAFETY: an absolute path; its dependencies come from System32 only.
        let module = unsafe {
            LoadLibraryExW(
                &HSTRING::from(path.as_os_str()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .ok()?;
        let find = |name: &[u8]| -> Option<Raw> {
            // SAFETY: `name` is NUL-terminated; the module stays loaded.
            unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }
        };
        // SAFETY: each symbol has the C signature caper_codecs.c gives it at
        // this API version, checked first.
        unsafe {
            let version = std::mem::transmute::<Raw, Version>(find(b"caper_codecs_version\0")?);
            if version() != VERSION {
                return None;
            }
            Some(Api {
                open: std::mem::transmute::<Raw, Open>(find(b"caper_codecs_open\0")?),
                send: std::mem::transmute::<Raw, Send>(find(b"caper_codecs_send\0")?),
                receive: std::mem::transmute::<Raw, Receive>(find(b"caper_codecs_receive\0")?),
                skip_top_layer: std::mem::transmute::<Raw, Flag>(find(
                    b"caper_codecs_skip_top_layer\0",
                )?),
                hardware: std::mem::transmute::<Raw, Query>(find(b"caper_codecs_hardware\0")?),
                reset: std::mem::transmute::<Raw, Action>(find(b"caper_codecs_reset\0")?),
                close: std::mem::transmute::<Raw, Action>(find(b"caper_codecs_close\0")?),
                set_output: find(b"caper_codecs_set_output\0")
                    .map(|raw| std::mem::transmute::<Raw, Size>(raw)),
            })
        }
    })
    .as_ref()
}

pub struct Codecs {
    api: &'static Api,
    decoder: *mut c_void,
    /// Opened to try the graphics card (decoding on one thread there).
    pub gpu: bool,
    /// Skipping the top temporal layer.
    skipping: bool,
}

// The decoder is used from one thread at a time.
unsafe impl std::marker::Send for Codecs {}

impl Drop for Codecs {
    fn drop(&mut self) {
        // SAFETY: `decoder` came from `open` and is closed once.
        unsafe { (self.api.close)(self.decoder) };
    }
}

impl Codecs {
    /// A decoder for `codec` ("hevc", "vp9" or "vp8") with the stream's
    /// parameter sets, on the graphics card first when `gpu`.
    pub fn new(codec: &str, header: &[u8], threads: usize, gpu: bool) -> Option<Self> {
        let api = api()?;
        let name = CString::new(codec).ok()?;
        // SAFETY: the name and header outlive the call, which copies them.
        let decoder = unsafe {
            (api.open)(
                name.as_ptr(),
                header.as_ptr(),
                c_int::try_from(header.len()).ok()?,
                threads.min(64) as c_int,
                c_int::from(gpu),
            )
        };
        (!decoder.is_null()).then_some(Self {
            api,
            decoder,
            gpu,
            skipping: false,
        })
    }

    /// Asks for pictures the graphics card decodes to come out shrunk there
    /// to `width`×`height` (even), so only that much is copied off the card.
    /// Others keep their size.
    pub fn shrink_to(&mut self, width: usize, height: usize) {
        if let Some(set_output) = self.api.set_output {
            let size = |value: usize| c_int::try_from(value).unwrap_or(0);
            // SAFETY: `decoder` is live.
            unsafe { set_output(self.decoder, size(width), size(height)) };
        }
    }

    /// Whether the graphics card decodes; `None` until a picture says.
    pub fn hardware(&self) -> Option<bool> {
        // SAFETY: `decoder` is live.
        match unsafe { (self.api.hardware)(self.decoder) } {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    /// One access unit (Annex B for HEVC); the pictures now ready.
    pub fn push(&mut self, data: &[u8], pts: i64) -> Vec<Frame> {
        let mut frames = Vec::new();
        let Ok(length) = c_int::try_from(data.len()) else {
            return frames;
        };
        // Full: take pictures out, then the same data again.
        // SAFETY: `decoder` is live; the data outlives the call, which copies it.
        while unsafe { (self.api.send)(self.decoder, data.as_ptr(), length, pts) } == 1 {
            if !self.drain(&mut frames) {
                break;
            }
        }
        self.drain(&mut frames);
        frames
    }

    /// No more input: the remaining pictures.
    pub fn flush(&mut self) -> Vec<Frame> {
        let mut frames = Vec::new();
        // SAFETY: `decoder` is live; null data flushes.
        while unsafe { (self.api.send)(self.decoder, std::ptr::null(), 0, 0) } == 1 {
            if !self.drain(&mut frames) {
                break;
            }
        }
        while self.drain(&mut frames) {}
        frames
    }

    /// Forget buffered pictures, for a seek.
    pub fn reset(&mut self) {
        // SAFETY: `decoder` is live.
        unsafe { (self.api.reset)(self.decoder) };
    }

    /// Skips the top temporal layer's unreferenced HEVC pictures (a phone's
    /// 60 fps video decodes at 30), or decodes them again. Returns whether
    /// that changed anything.
    pub fn skip_top_layer(&mut self, skip: bool) -> bool {
        if self.skipping == skip {
            return false;
        }
        // SAFETY: `decoder` is live.
        let layered = unsafe { (self.api.skip_top_layer)(self.decoder, c_int::from(skip)) } != 0;
        self.skipping = skip && layered;
        layered
    }

    /// Takes out every ready picture; false once the decoder has ended
    /// (after a flush) or keeps failing.
    fn drain(&mut self, frames: &mut Vec<Frame>) -> bool {
        let mut failures = 0;
        loop {
            // SAFETY: zeroed is a valid CaperFrame (null pointers).
            let mut out: CaperFrame = unsafe { std::mem::zeroed() };
            // SAFETY: `decoder` is live and `out` is a valid out pointer.
            match unsafe { (self.api.receive)(self.decoder, &mut out) } {
                1 => {
                    // SAFETY: `out` describes planes valid until the next call.
                    if let Some(frame) = unsafe { frame(&out) } {
                        frames.push(frame);
                    }
                }
                0 => return true,
                -1 => return false,
                // A damaged picture, or one Caper cannot read: the next.
                _ => {
                    failures += 1;
                    if failures > 64 {
                        return false;
                    }
                }
            }
        }
    }
}

/// Copies a decoded picture.
///
/// # Safety
/// `out` must describe a picture just returned by `caper_codecs_receive`.
unsafe fn frame(out: &CaperFrame) -> Option<Frame> {
    let width = usize::try_from(out.width).ok().filter(|width| *width > 0)?;
    let height = usize::try_from(out.height)
        .ok()
        .filter(|height| *height > 0)?;
    let depth = u8::try_from(out.depth)
        .ok()
        .filter(|depth| (8..=16).contains(depth))?;
    let wide = out.bytes == 2;
    let stride = |index: usize| usize::try_from(out.strides[index]).ok().filter(|s| *s > 0);
    let code = |value: i32| u8::try_from(value).unwrap_or(2);
    let color = Color {
        primaries: code(out.primaries),
        transfer: code(out.transfer),
        matrix: code(out.matrix),
        full_range: out.full_range != 0,
    };
    let chroma_rows = crate::picture::chroma(height);
    // SAFETY (slices): the DLL's planes hold `stride` bytes for each row.
    if out.semi_planar != 0 {
        // NV12, or P010 (10 bits high); P016 is not read.
        if depth > 10 || out.planes[0].is_null() || out.planes[1].is_null() {
            return None;
        }
        let (luma_stride, chroma_stride) = (stride(0)?, stride(1)?);
        let (luma, chroma) = unsafe {
            (
                std::slice::from_raw_parts(out.planes[0], luma_stride * height),
                std::slice::from_raw_parts(out.planes[1], chroma_stride * chroma_rows),
            )
        };
        return Frame::from_semi_planar(
            width,
            height,
            wide,
            luma,
            chroma,
            [luma_stride, chroma_stride],
            color,
            out.pts,
        );
    }
    let layout = match out.layout {
        0 => Layout::Mono,
        1 => Layout::Yuv420,
        2 => Layout::Yuv422,
        _ => Layout::Yuv444,
    };
    let plane = |index: usize| -> Option<Plane<'_>> {
        if index > 0 && layout == Layout::Mono {
            return Some(Plane {
                data: &[],
                stride: 0,
                wide,
            });
        }
        let rows = if index > 0 && layout == Layout::Yuv420 {
            chroma_rows
        } else {
            height
        };
        let stride = stride(index)?;
        if out.planes[index].is_null() {
            return None;
        }
        Some(Plane {
            data: unsafe { std::slice::from_raw_parts(out.planes[index], stride * rows) },
            stride,
            wide,
        })
    };
    let planes = [plane(0)?, plane(1)?, plane(2)?];
    Some(Frame::from_planes(
        width, height, depth, layout, planes, color, out.pts,
    ))
}
