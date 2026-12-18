//! DPDFNet noise suppression for the Android and Apple capture pipelines,
//! as the C API in `CaperDpdfnet.h` (each app's audio sources include it).
//! The engine is `apps/native/denoise`, shared with desktop and web.
#![allow(unsafe_code, non_snake_case)]

use caper_denoise::{Denoiser, HOP, Model};
use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// One microphone's denoiser: fresh recurrent state and overlap-add history.
pub struct CaperDpdfnet(Denoiser);

/// Compiles the model at `model_path` into a fresh denoiser, or returns
/// null. Call off the audio callback; `CaperDpdfnetDestroy` frees it all.
///
/// # Safety
/// `model_path` must be null or a NUL-terminated UTF-8 path.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CaperDpdfnetCreate(model_path: *const c_char) -> *mut CaperDpdfnet {
    if model_path.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: a NUL-terminated string under this function's contract.
    let path = unsafe { CStr::from_ptr(model_path) };
    catch_unwind(|| {
        let path = path.to_str().map_err(|e| e.to_string())?;
        Ok::<_, String>(Box::into_raw(Box::new(CaperDpdfnet(Denoiser::new(
            &Model::new(&std::fs::read(path).map_err(|e| e.to_string())?)?,
        )))))
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `engine` must be null or come from `CaperDpdfnetCreate`, destroyed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CaperDpdfnetDestroy(engine: *mut CaperDpdfnet) {
    if !engine.is_null() {
        // SAFETY: created by Box::into_raw in CaperDpdfnetCreate.
        drop(unsafe { Box::from_raw(engine) });
    }
}

/// # Safety
/// `engine` must be null or a live denoiser not used concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CaperDpdfnetReset(engine: *mut CaperDpdfnet) {
    // SAFETY: a live, exclusively used denoiser under this contract.
    if let Some(engine) = unsafe { engine.as_mut() } {
        engine.0.reset();
    }
}

/// Denoises one 10 ms hop of normalized 48 kHz mono PCM. Returns 1, or 0
/// when the denoiser cannot produce valid audio (the caller then stops using
/// it; raw capture is not a fallback).
///
/// # Safety
/// `engine` must be a live denoiser not used concurrently; `input` and
/// `output` must each reference 480 floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CaperDpdfnetProcess(
    engine: *mut CaperDpdfnet,
    input: *const f32,
    output: *mut f32,
) -> i32 {
    if engine.is_null() || input.is_null() || output.is_null() {
        return 0;
    }
    // SAFETY: the pointers satisfy this function's contract.
    let (engine, input, output) = unsafe {
        (
            &mut *engine,
            &*input.cast::<[f32; HOP]>(),
            &mut *output.cast::<[f32; HOP]>(),
        )
    };
    match catch_unwind(AssertUnwindSafe(|| engine.0.process(input))) {
        Ok(Ok(samples)) => {
            *output = samples;
            1
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_api_denoises_with_the_shipped_model_and_rejects_bad_input() {
        let path = std::ffi::CString::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../web/public/audio/dpdfnet8-v2/dpdfnet8_48khz_hr.onnx"
        ))
        .unwrap();
        // SAFETY: valid paths, live engines and 480-float buffers throughout.
        unsafe {
            assert!(CaperDpdfnetCreate(c"/missing/model.onnx".as_ptr()).is_null());
            let engine = CaperDpdfnetCreate(path.as_ptr());
            assert!(!engine.is_null());
            let input: Vec<f32> = (0..HOP).map(|i| (i as f32 * 0.04).sin() * 0.1).collect();
            let run = |engine| {
                (0..6)
                    .map(|_| {
                        let mut output = [f32::NAN; HOP];
                        assert_eq!(
                            CaperDpdfnetProcess(engine, input.as_ptr(), output.as_mut_ptr()),
                            1
                        );
                        output
                    })
                    .collect::<Vec<_>>()
            };
            let first = run(engine);
            // Silent while overlap-add and the model's own lookahead fill, then audio.
            assert!(first[0].iter().all(|&x| x == 0.0));
            assert!(first.iter().flatten().all(|x| x.is_finite()));
            assert!(first[5].iter().any(|&x| x != 0.0));
            CaperDpdfnetReset(engine);
            assert_eq!(run(engine), first);
            let mut again = [0.0f32; HOP];
            assert_eq!(
                CaperDpdfnetProcess(engine, std::ptr::null(), again.as_mut_ptr()),
                0
            );
            CaperDpdfnetDestroy(engine);
        }
    }
}
