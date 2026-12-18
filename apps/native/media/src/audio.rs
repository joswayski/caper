//! Interleaved float PCM to another channel count and sample rate, for when
//! Media Foundation hands out a format the player or the AAC encoder cannot
//! take (the player wants 48 kHz stereo; the encoder 44.1 or 48 kHz, one or
//! two channels).

pub struct Converter {
    from_rate: u32,
    to_rate: u32,
    from_channels: usize,
    to_channels: usize,
    /// The input position of the next output frame, relative to `previous`.
    position: f64,
    /// The last input frame of the previous chunk, already mixed.
    previous: Option<Vec<f32>>,
}

impl Converter {
    pub fn new(from_rate: u32, from_channels: usize, to_rate: u32, to_channels: usize) -> Self {
        Self {
            from_rate: from_rate.max(1),
            to_rate: to_rate.max(1),
            from_channels: from_channels.max(1),
            to_channels: to_channels.max(1),
            position: 0.0,
            previous: None,
        }
    }

    /// One input frame mixed to the output's channels: mono is copied to
    /// both sides, 5.1 and 7.1 fold their centre and surrounds in (ITU
    /// BS.775 weights, normalised), anything else keeps its first two.
    fn mix(&self, frame: &[f32]) -> Vec<f32> {
        let (left, right) = match frame.len() {
            1 => (frame[0], frame[0]),
            count if count >= 6 => {
                const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
                let scale = 1.0 / (1.0 + 2.0 * SIDE);
                (
                    (frame[0] + SIDE * frame[2] + SIDE * frame[4]) * scale,
                    (frame[1] + SIDE * frame[2] + SIDE * frame[5]) * scale,
                )
            }
            _ => (frame[0], frame[1]),
        };
        match self.to_channels {
            1 if frame.len() == 1 => vec![frame[0]],
            1 => vec![(left + right) / 2.0],
            channels => {
                let mut out = vec![0.0; channels];
                out[0] = left;
                out[1] = right;
                out
            }
        }
    }

    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        let frames: Vec<Vec<f32>> = input
            .chunks_exact(self.from_channels)
            .map(|frame| self.mix(frame))
            .collect();
        if self.from_rate == self.to_rate {
            return frames.concat();
        }
        let mut buffer: Vec<Vec<f32>> = self.previous.take().into_iter().collect();
        buffer.extend(frames);
        let step = f64::from(self.from_rate) / f64::from(self.to_rate);
        let mut out = Vec::new();
        while self.position + 1.0 < buffer.len() as f64 {
            let index = self.position as usize;
            let fraction = (self.position - index as f64) as f32;
            for (a, b) in buffer[index].iter().zip(&buffer[index + 1]) {
                out.push(a + (b - a) * fraction);
            }
            self.position += step;
        }
        if let Some(last) = buffer.pop() {
            self.position -= buffer.len() as f64;
            self.previous = Some(last);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_and_surround_become_stereo() {
        let mut mono = Converter::new(48_000, 1, 48_000, 2);
        assert_eq!(mono.push(&[0.5, -0.25]), [0.5, 0.5, -0.25, -0.25]);
        let mut surround = Converter::new(48_000, 6, 48_000, 2);
        let out = surround.push(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert!(out[0] > 0.4 && out[1] == 0.0, "{out:?}");
        let mut down = Converter::new(48_000, 2, 48_000, 1);
        assert_eq!(down.push(&[1.0, 0.0]), [0.5]);
    }

    #[test]
    fn resampling_keeps_length_and_continuity_across_chunks() {
        // One second of a 441 Hz sine at 44.1 kHz, fed in uneven chunks.
        let input: Vec<f32> = (0..44_100)
            .map(|index| (index as f32 * 441.0 * std::f32::consts::TAU / 44_100.0).sin())
            .collect();
        let mut converter = Converter::new(44_100, 1, 48_000, 1);
        let mut out = Vec::new();
        for chunk in input.chunks(1000) {
            out.extend(converter.push(chunk));
        }
        assert!((47_990..=48_000).contains(&out.len()), "{}", out.len());
        // Every output sample matches the sine at its own time.
        for (index, value) in out.iter().enumerate() {
            let expected = (index as f32 * 441.0 * std::f32::consts::TAU / 48_000.0).sin();
            assert!(
                (value - expected).abs() < 0.01,
                "{index}: {value} vs {expected}"
            );
        }
    }
}
