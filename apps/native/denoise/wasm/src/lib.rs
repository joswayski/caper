//! WebAssembly exports for the browser worker
//! (`apps/web/public/audio/dpdfnet-engine-v1/worker.js`).
//! A plain C ABI over linear memory: the worker copies the model in, creates
//! one denoiser per capture and exchanges each hop through its buffer.
#![allow(unsafe_code)]

use caper_denoise::{Denoiser, HOP, Model};

/// A denoiser and the 480-sample buffer each hop is passed through.
pub struct Engine {
    denoiser: Denoiser,
    hop: [f32; HOP],
}

/// Space for `len` model bytes; `caper_engine_new` takes it back.
#[unsafe(no_mangle)]
pub extern "C" fn caper_alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Compiles the model in `bytes` (from `caper_alloc(len)`, freed here) and
/// returns a fresh denoiser, or null if the model is unusable.
///
/// # Safety
/// `bytes` must come from `caper_alloc(len)` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn caper_engine_new(bytes: *mut u8, len: usize) -> *mut Engine {
    // SAFETY: allocated by caper_alloc with this length.
    let bytes = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(bytes, len)) };
    match Model::new(&bytes) {
        Ok(model) => Box::into_raw(Box::new(Engine {
            denoiser: Denoiser::new(&model),
            hop: [0.0; HOP],
        })),
        Err(_) => std::ptr::null_mut(),
    }
}

/// The engine's hop buffer: write 480 input samples, call
/// `caper_engine_process`, read 480 output samples.
///
/// # Safety
/// `engine` must come from `caper_engine_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn caper_engine_hop(engine: *mut Engine) -> *mut f32 {
    // SAFETY: a live engine.
    unsafe { (*engine).hop.as_mut_ptr() }
}

/// Back to a fresh capture's state, as after `caper_engine_new`.
///
/// # Safety
/// `engine` must come from `caper_engine_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn caper_engine_reset(engine: *mut Engine) {
    // SAFETY: a live engine, used by one worker thread.
    unsafe { (*engine).denoiser.reset() }
}

/// Denoises the hop buffer in place. Returns 1, or 0 when the output is
/// invalid (the engine must not be used again).
///
/// # Safety
/// `engine` must come from `caper_engine_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn caper_engine_process(engine: *mut Engine) -> i32 {
    // SAFETY: a live engine, used by one worker thread.
    let engine = unsafe { &mut *engine };
    match engine.denoiser.process(&engine.hop) {
        Ok(output) => {
            engine.hop = output;
            1
        }
        Err(_) => 0,
    }
}
