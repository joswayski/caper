//! Parity and speed harness (not shipped).
//!   parity MODEL PCM_IN OUT_DIR            denoise raw f32 48 kHz PCM; write
//!                                          out.f32 (PCM), spec_in.f32 (per-hop
//!                                          analysis spectra) and timings
//!   parity MODEL PCM_IN OUT_DIR SPECTRA    synthesize SPECTRA (another engine's
//!                                          per-hop output) through the same STFT
use caper_denoise::{Denoiser, HOP, Model};
use std::time::Instant;

fn floats(path: &str) -> Vec<f32> {
    std::fs::read(path)
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

fn write(path: String, data: &[f32]) {
    std::fs::write(
        path,
        data.iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<u8>>(),
    )
    .unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let model = Model::new(&std::fs::read(&args[1]).unwrap()).unwrap();
    let pcm = floats(&args[2]);
    let out = &args[3];
    let hops = pcm.len() / HOP;
    if let Some(spectra) = args.get(4) {
        let spectra = floats(spectra);
        let mut stream = caper_denoise::__stft_for_parity();
        let mut pcm_out = Vec::with_capacity(hops * HOP);
        for h in 0..hops {
            let hop: [f32; HOP] = pcm[h * HOP..(h + 1) * HOP].try_into().unwrap();
            let frame = stream
                .process(&hop, |_, o| {
                    o.copy_from_slice(&spectra[h * o.len()..(h + 1) * o.len()]);
                    Ok(())
                })
                .unwrap();
            pcm_out.extend_from_slice(&frame);
        }
        write(format!("{out}/replay.f32"), &pcm_out);
        return;
    }
    let mut denoiser = Denoiser::new(&model);
    let mut pcm_out = Vec::with_capacity(hops * HOP);
    let mut times = Vec::with_capacity(hops);
    for h in 0..hops {
        let hop: [f32; HOP] = pcm[h * HOP..(h + 1) * HOP].try_into().unwrap();
        let started = Instant::now();
        let frame = denoiser.process(&hop).unwrap();
        times.push(started.elapsed().as_secs_f64() * 1e3);
        pcm_out.extend_from_slice(&frame);
    }
    write(format!("{out}/out.f32"), &pcm_out);
    let mut spec_in = Vec::with_capacity(hops * 962);
    let mut stream = caper_denoise::__stft_for_parity();
    for h in 0..hops {
        let hop: [f32; HOP] = pcm[h * HOP..(h + 1) * HOP].try_into().unwrap();
        stream
            .process(&hop, |s, o| {
                spec_in.extend_from_slice(s);
                o.fill(0.0);
                Ok(())
            })
            .unwrap();
    }
    write(format!("{out}/spec_in.f32"), &spec_in);
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    println!(
        "{hops} hops: mean {mean:.3} ms, p50 {:.3}, p99 {:.3}, max {:.3} ms per 10 ms hop (RTF {:.3})",
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times[times.len() - 1],
        mean / 10.0
    );
}
