//! Pitch-synchronous time stretching for the jitter buffer, the way
//! libwebrtc's NetEq accelerates and preemptively expands: to change the
//! delay it removes or repeats one pitch period of real speech, crossfaded
//! so the seam falls between two near-identical periods, instead of
//! dropping a frame or inserting synthetic concealment. Audio that is
//! neither periodic nor quiet is left alone.

use crate::audio::RATE;

const MS: usize = (RATE / 1000) as usize;
/// Pitch periods searched: 2.5 ms (400 Hz) to 15 ms (67 Hz).
const MIN_PERIOD: usize = 5 * MS / 2;
const MAX_PERIOD: usize = 15 * MS;
/// Samples per channel `stretch` looks at when it can: two of the longest
/// periods. With less (down to `MIN_SPAN`) it only finds shorter periods.
pub const SPAN: usize = 2 * MAX_PERIOD;
pub const MIN_SPAN: usize = 20 * MS;
/// Normalized correlation at which two periods count as the same sound;
/// NetEq uses 0.9 too.
const PERIODIC: f64 = 0.9;
/// Below this RMS any cut is inaudible.
const QUIET_RMS: f64 = 300.0;

/// Removes (`lengthen` false) or repeats one pitch period at the start of
/// interleaved `pcm`, which holds at least `MIN_SPAN` samples per channel.
/// Returns how many samples per channel it consumed from the start and what
/// to play instead, or `None` when the audio is not periodic enough to
/// change unnoticed.
pub fn stretch(pcm: &[i16], channels: usize, lengthen: bool) -> Option<(usize, Vec<i16>)> {
    let mono: Vec<f64> = pcm
        .chunks_exact(channels)
        .take(SPAN)
        .map(|frame| frame.iter().map(|&s| f64::from(s)).sum::<f64>() / channels as f64)
        .collect();
    if mono.len() < MIN_SPAN {
        return None;
    }
    let quiet = (mono.iter().map(|s| s * s).sum::<f64>() / mono.len() as f64).sqrt() < QUIET_RMS;
    let (period, correlation) = best_period(&mono);
    if !quiet && correlation < PERIODIC {
        return None;
    }
    let at = |i: usize, c: usize| f64::from(pcm[i * channels + c]);
    let mut out = Vec::with_capacity(3 * period * channels);
    if lengthen {
        // Periods A and B become A, B fading into A, then B: each seam joins
        // the end of a period to the start of the one that follows it.
        out.extend_from_slice(&pcm[..period * channels]);
    }
    for i in 0..period {
        let w = (i + 1) as f64 / (period + 1) as f64;
        for c in 0..channels {
            let (from, to) = if lengthen {
                (at(period + i, c), at(i, c))
            } else {
                (at(i, c), at(period + i, c))
            };
            out.push((from * (1.0 - w) + to * w).round() as i16);
        }
    }
    if lengthen {
        out.extend_from_slice(&pcm[period * channels..2 * period * channels]);
    }
    Some((2 * period, out))
}

/// The lag from `MIN_PERIOD` up to `MAX_PERIOD` (or half of `x`) where the
/// signal best matches itself one lag later, and that normalized
/// correlation. Among lags nearly as good (whole multiples of a high
/// voice's period), the longest wins: one stretch then moves the delay
/// further, so it converges in fewer, equally clean steps.
fn best_period(x: &[f64]) -> (usize, f64) {
    let correlations: Vec<(usize, f64)> = (MIN_PERIOD..=MAX_PERIOD.min(x.len() / 2))
        .map(|lag| {
            let (a, b) = (&x[..lag], &x[lag..2 * lag]);
            let dot: f64 = a.iter().zip(b).map(|(p, q)| p * q).sum();
            let energy =
                a.iter().map(|p| p * p).sum::<f64>() * b.iter().map(|q| q * q).sum::<f64>();
            (
                lag,
                if energy > 0.0 {
                    dot / energy.sqrt()
                } else {
                    0.0
                },
            )
        })
        .collect();
    let best = correlations.iter().map(|c| c.1).fold(f64::MIN, f64::max);
    correlations
        .into_iter()
        .rev()
        .find(|c| c.1 >= best - 0.01)
        .unwrap_or((MIN_PERIOD, best))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, amplitude: f64, len: usize) -> Vec<i16> {
        (0..len)
            .map(|n| {
                (amplitude * (2.0 * std::f64::consts::PI * hz * n as f64 / f64::from(RATE)).sin())
                    as i16
            })
            .collect()
    }

    #[test]
    fn voiced_audio_shrinks_and_grows_by_one_period_without_a_seam() {
        // 200 Hz: a 240-sample period, so whole multiples of 240 (the
        // longest that fits in `MAX_PERIOD`: 720).
        let pcm = tone(200.0, 8_000.0, SPAN);
        let (used, shorter) = stretch(&pcm, 1, false).unwrap();
        assert_eq!(used - shorter.len(), 720);
        let (used, longer) = stretch(&pcm, 1, true).unwrap();
        assert_eq!(longer.len() - used, 720);
        // The result continues into what follows as the tone itself does:
        // no sample-to-sample jump bigger than the tone's own steepest step.
        let steepest = 8_000.0 * 2.0 * std::f64::consts::PI * 200.0 / f64::from(RATE);
        for out in [shorter, longer] {
            let joined: Vec<i16> = out.iter().chain(&pcm[used..]).copied().collect();
            let jump = joined
                .windows(2)
                .map(|w| (f64::from(w[1]) - f64::from(w[0])).abs())
                .fold(0.0, f64::max);
            assert!(jump <= steepest * 1.05, "{jump} > {steepest}");
        }
    }

    #[test]
    fn loud_noise_is_left_alone_and_quiet_noise_is_not() {
        let mut rng = fastrand::Rng::with_seed(7);
        let loud: Vec<i16> = (0..SPAN).map(|_| rng.i16(-8_000..8_000)).collect();
        assert!(stretch(&loud, 1, false).is_none());
        assert!(stretch(&loud, 1, true).is_none());
        let quiet: Vec<i16> = (0..SPAN).map(|_| rng.i16(-200..200)).collect();
        assert!(stretch(&quiet, 1, false).is_some());
    }

    #[test]
    fn stereo_keeps_its_channels_apart() {
        let left = tone(200.0, 8_000.0, SPAN);
        let pcm: Vec<i16> = left.iter().flat_map(|&s| [s, -s]).collect();
        let (_, out) = stretch(&pcm, 2, true).unwrap();
        assert!(out.as_chunks::<2>().0.iter().all(|f| f[0] == -f[1]));
    }
}
