//! Turns a file's decoded samples into what the audio output takes: stereo at the output's
//! sample rate. The output stays open across tracks, so a change of rate or channel count
//! never stops the sound.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};
use symphonia::core::audio::Channels;

pub const OUT_CHANNELS: usize = 2;

/// Input frames per resampler step: about 23 ms at 44.1 kHz.
const CHUNK: usize = 1024;

/// How a file's channels reach the left and right output.
#[derive(Debug, Clone, PartialEq)]
struct Mix(Vec<(f32, f32)>);

impl Mix {
    fn new(channels: &Channels) -> Self {
        let count = channels.count();
        if count == 1 {
            return Self(vec![(1.0, 1.0)]);
        }
        if let Channels::Positioned(positions) = channels {
            let weights: Vec<_> = positions
                .iter_names()
                .map(|(name, _)| Self::weight(name))
                .collect();
            if count > 2 && weights.len() == count {
                return Self(Self::normalised(weights));
            }
        }
        // Stereo, or no positions known: the first two play as left and right, the rest on both.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        Self(Self::normalised(
            (0..count)
                .map(|c| match c {
                    0 => (1.0, 0.0),
                    1 => (0.0, 1.0),
                    _ => (half, half),
                })
                .collect(),
        ))
    }

    /// Left channels go left, right ones right, the rest to both at -3 dB; LFE is left out.
    fn weight(name: &str) -> (f32, f32) {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        if name.starts_with("LFE") {
            (0.0, 0.0)
        } else if name.contains("LEFT") {
            (1.0, 0.0)
        } else if name.contains("RIGHT") {
            (0.0, 1.0)
        } else {
            (half, half)
        }
    }

    /// Scaled so a full-scale signal on every channel cannot clip.
    fn normalised(weights: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
        let left: f32 = weights.iter().map(|w| w.0).sum();
        let right: f32 = weights.iter().map(|w| w.1).sum();
        let most = left.max(right);
        if most <= 1.0 {
            return weights;
        }
        weights
            .into_iter()
            .map(|(l, r)| (l / most, r / most))
            .collect()
    }

    fn apply(&self, samples: &[f32], out: &mut Vec<f32>) {
        let channels = self.0.len();
        if channels == 2 {
            out.extend_from_slice(samples);
            return;
        }
        for frame in samples.chunks_exact(channels) {
            let (mut l, mut r) = (0.0, 0.0);
            for (sample, (wl, wr)) in frame.iter().zip(&self.0) {
                l += sample * wl;
                r += sample * wr;
            }
            out.push(l);
            out.push(r);
        }
    }
}

struct Resampling {
    resampler: Fft<f32>,
    /// Stereo input waiting for a full step.
    pending: Vec<f32>,
    /// One step's output.
    step: Vec<f32>,
    /// Output frames still to drop: the resampler's delay at the start.
    delay_left: usize,
    /// Input frames taken since the start or the last reset.
    taken: u64,
    /// Output frames given since then.
    given: u64,
}

impl Resampling {
    fn new(from: u32, to: u32) -> Self {
        let resampler = Fft::<f32>::new(
            from as usize,
            to as usize,
            CHUNK,
            OUT_CHANNELS,
            FixedSync::Input,
        )
        .expect("resampler for audio sample rates");
        let step = vec![0.0; resampler.output_frames_max() * OUT_CHANNELS];
        let delay_left = resampler.output_delay();
        Self {
            resampler,
            pending: Vec::new(),
            step,
            delay_left,
            taken: 0,
            given: 0,
        }
    }

    /// Runs one step on the first `frames` pending frames (fewer than a step pads with
    /// silence) and gives the output, without the start delay and never past `limit`.
    fn step(&mut self, frames: usize, limit: u64, out: &mut Vec<f32>) {
        let need = self.resampler.input_frames_next();
        let input = InterleavedSlice::new(&self.pending[..], OUT_CHANNELS, frames)
            .expect("pending holds the frames");
        let mut output = InterleavedSlice::new_mut(
            &mut self.step[..],
            OUT_CHANNELS,
            self.resampler.output_frames_max(),
        )
        .expect("step buffer is output_frames_max long");
        let indexing = Indexing {
            partial_len: (frames < need).then_some(frames),
            ..Default::default()
        };
        let (_, made) = self
            .resampler
            .process_into_buffer(&input, &mut output, Some(&indexing))
            .expect("resampler buffers are the sizes it asked for");
        self.pending.drain(..frames * OUT_CHANNELS);
        self.taken += frames as u64;
        let dropped = self.delay_left.min(made);
        self.delay_left -= dropped;
        let wanted = (made - dropped).min(limit.saturating_sub(self.given) as usize);
        out.extend_from_slice(
            &self.step[dropped * OUT_CHANNELS..(dropped + wanted) * OUT_CHANNELS],
        );
        self.given += wanted as u64;
    }
}

/// Converts one file, or several in a row that share their rate and channels.
pub struct Converter {
    rate: u32,
    mix: Mix,
    resampling: Option<Resampling>,
    out_rate: u32,
}

impl Converter {
    pub fn new(rate: u32, channels: &Channels, out_rate: u32) -> Self {
        Self {
            rate,
            mix: Mix::new(channels),
            resampling: (rate != out_rate).then(|| Resampling::new(rate, out_rate)),
            out_rate,
        }
    }

    /// Whether a file can follow on in this converter without a break in the sound.
    pub fn takes(&self, rate: u32, channels: &Channels) -> bool {
        self.rate == rate && self.mix == Mix::new(channels)
    }

    /// Converts interleaved samples in the file's layout and adds them to `out`. A resampler
    /// holds some back until it has a full step.
    pub fn convert(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        let Some(r) = &mut self.resampling else {
            return self.mix.apply(samples, out);
        };
        self.mix.apply(samples, &mut r.pending);
        loop {
            let need = r.resampler.input_frames_next();
            if r.pending.len() < need * OUT_CHANNELS {
                break;
            }
            r.step(need, u64::MAX, out);
        }
    }

    /// Output frames still to come for the input given so far: where a file that follows in
    /// this converter starts, counted from the output given.
    pub fn held(&self) -> u64 {
        self.resampling
            .as_ref()
            .map_or(0, |r| self.total(r) - r.given)
    }

    fn total(&self, r: &Resampling) -> u64 {
        let length = (r.taken + (r.pending.len() / OUT_CHANNELS) as u64) * u64::from(self.out_rate);
        (length as f64 / f64::from(self.rate)).round() as u64
    }

    /// Adds what is held back, so the output is exactly as long as the input at the new rate.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let Some(r) = &self.resampling else {
            return;
        };
        let total = self.total(r);
        let r = self.resampling.as_mut().expect("checked above");
        while r.given < total {
            let frames = (r.pending.len() / OUT_CHANNELS).min(r.resampler.input_frames_next());
            r.step(frames, total, out);
        }
        r.pending.clear();
    }

    /// Forgets everything held, for a seek.
    pub fn reset(&mut self) {
        if let Some(r) = &mut self.resampling {
            r.resampler.reset();
            r.pending.clear();
            r.delay_left = r.resampler.output_delay();
            (r.taken, r.given) = (0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphonia::core::audio::Position;

    fn noise(frames: usize, channels: usize) -> Vec<f32> {
        let mut x: u32 = 12345;
        (0..frames * channels)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 8) as f32 / (1 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn stereo() -> Channels {
        Channels::Positioned(Position::FRONT_LEFT | Position::FRONT_RIGHT)
    }

    fn run(c: &mut Converter, samples: &[f32], pieces: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for part in samples.chunks(samples.len().div_ceil(pieces)) {
            c.convert(part, &mut out);
        }
        c.finish(&mut out);
        out
    }

    #[test]
    fn same_rate_stereo_is_unchanged() {
        let input = noise(5000, 2);
        let mut c = Converter::new(48000, &stereo(), 48000);
        assert_eq!(run(&mut c, &input, 7), input);
    }

    #[test]
    fn mono_plays_on_both_sides_unchanged() {
        let input = noise(5000, 1);
        let mut c = Converter::new(48000, &Channels::Positioned(Position::FRONT_CENTER), 48000);
        let out = run(&mut c, &input, 3);
        let expected: Vec<f32> = input.iter().flat_map(|&s| [s, s]).collect();
        assert_eq!(out, expected);
    }

    #[test]
    fn surround_is_mixed_down_without_clipping() {
        let layout = Position::FRONT_LEFT
            | Position::FRONT_RIGHT
            | Position::FRONT_CENTER
            | Position::LFE1
            | Position::SIDE_LEFT
            | Position::SIDE_RIGHT;
        let mut c = Converter::new(48000, &Channels::Positioned(layout), 48000);
        let out = run(&mut c, &[1.0; 6 * 10], 1);
        assert_eq!(out.len(), 20);
        assert!(out.iter().all(|&s| (s - 1.0).abs() < 1e-6), "{out:?}");
        let mut c = Converter::new(48000, &Channels::Positioned(layout), 48000);
        let out = run(&mut c, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0], 1);
        assert_eq!(out, [0.0, 0.0], "LFE is left out");
    }

    #[test]
    fn unpositioned_extra_channels_play_on_both_sides() {
        let mut c = Converter::new(48000, &Channels::Discrete(3), 48000);
        let out = run(&mut c, &[0.0, 0.0, 1.0], 1);
        assert!(out[0] > 0.3 && out[0] == out[1], "{out:?}");
    }

    #[test]
    fn resampled_length_matches_the_time() {
        for (from, frames) in [(44100, 44100), (44100, 1000), (96000, 123_457), (44100, 10)] {
            let mut c = Converter::new(from, &stereo(), 48000);
            let out = run(&mut c, &noise(frames, 2), 5);
            let expected = (frames as f64 * 48000.0 / f64::from(from)).round() as usize;
            assert_eq!(out.len(), expected * 2, "{from} Hz, {frames} frames");
        }
    }

    #[test]
    fn resampling_keeps_the_sound_in_time() {
        // A 1 kHz tone at 44.1 kHz comes out as the same tone at 48 kHz, without a delay.
        let tone = |rate: f64, n: usize| -> Vec<f32> {
            (0..n)
                .flat_map(|i| {
                    let s = (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / rate).sin() as f32;
                    [s, s]
                })
                .collect()
        };
        let mut c = Converter::new(44100, &stereo(), 48000);
        let out = run(&mut c, &tone(44100.0, 44100), 9);
        let expected = tone(48000.0, 48000);
        let middle = 2000..46000;
        let worst = middle
            .map(|i| (out[i * 2] - expected[i * 2]).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-3, "largest difference {worst}");
    }

    #[test]
    fn held_is_what_finish_gives() {
        for frames in [0, 5, 1000, 44100, 50_001] {
            let mut c = Converter::new(44100, &stereo(), 48000);
            let mut out = Vec::new();
            c.convert(&noise(frames, 2), &mut out);
            let held = c.held();
            let given = out.len();
            c.finish(&mut out);
            assert_eq!((out.len() - given) / 2, held as usize, "{frames} frames");
        }
        assert_eq!(Converter::new(48000, &stereo(), 48000).held(), 0);
    }

    #[test]
    fn reset_starts_over() {
        let input = noise(3000, 2);
        let mut c = Converter::new(44100, &stereo(), 48000);
        let first = run(&mut c, &input, 1);
        let mut c2 = Converter::new(44100, &stereo(), 48000);
        c2.convert(&noise(777, 2), &mut Vec::new());
        c2.reset();
        assert_eq!(run(&mut c2, &input, 1), first);
    }

    #[test]
    fn takes_only_the_same_rate_and_layout() {
        let c = Converter::new(44100, &stereo(), 48000);
        assert!(c.takes(44100, &stereo()));
        assert!(!c.takes(48000, &stereo()));
        assert!(!c.takes(44100, &Channels::Positioned(Position::FRONT_CENTER)));
    }
}
