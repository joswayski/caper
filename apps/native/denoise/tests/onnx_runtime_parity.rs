//! The engine against ONNX Runtime 1.23.2 on recorded speech in noise
//! (`tests/data/reference.py` regenerates the reference). Every output sample
//! must stay within half a 16-bit step of ONNX Runtime's: the captured audio
//! leaves the device as 16-bit PCM and then Opus, so a smaller difference
//! moves a sent sample by at most one 16-bit step, if at all.

use caper_denoise::{Denoiser, HOP, Model};
use std::path::Path;

const HALF_STEP: f32 = 0.5 / 32768.0;

fn read(path: &str) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read(root.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn largest_difference(model: &str, reference: &str) -> f32 {
    let model = Model::new(&read(model)).unwrap();
    let input: Vec<f32> = read("tests/data/speech-noise.s16")
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
        .collect();
    let expected: Vec<f32> = read(reference)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert_eq!(input.len(), expected.len());
    let mut denoiser = Denoiser::new(&model);
    let mut largest = 0.0f32;
    for (hop, expected) in input
        .as_chunks::<HOP>()
        .0
        .iter()
        .zip(expected.as_chunks::<HOP>().0)
    {
        let output = denoiser.process(hop).unwrap();
        for (actual, expected) in output.iter().zip(expected) {
            largest = largest.max((actual - expected).abs());
        }
    }
    largest
}

#[test]
fn dpdfnet8_matches_onnx_runtime() {
    let difference = largest_difference(
        "../../web/public/audio/dpdfnet8-v2/dpdfnet8_48khz_hr.onnx",
        "tests/data/ort-dpdfnet8.f32",
    );
    assert!(difference < HALF_STEP, "largest difference {difference:e}");
}

#[test]
fn dpdfnet2_matches_onnx_runtime() {
    let difference = largest_difference(
        "../../web/public/audio/dpdfnet2-v1/dpdfnet2_48khz_hr.onnx",
        "tests/data/ort-dpdfnet2.f32",
    );
    assert!(difference < HALF_STEP, "largest difference {difference:e}");
}
