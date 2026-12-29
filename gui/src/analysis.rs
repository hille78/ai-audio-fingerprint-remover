//! Decoding, waveform peaks and spectrograms.

use std::{fs::File, path::Path, sync::Arc};

use rodio::{Decoder, Source as _};
use rustfft::{FftPlanner, num_complex::Complex};

pub const SPEC_W: usize = 1200;
pub const SPEC_H: usize = 512;
const FFT: usize = 2048;
const FLOOR_DB: f32 = -100.0;
/// Decoded audio is held in memory, so previews stop at this length.
const MAX_SECONDS: usize = 30 * 60;

pub struct Track {
    /// Interleaved samples.
    pub samples: Arc<Vec<i16>>,
    pub channels: usize,
    pub rate: u32,
    /// (min, max) per column.
    pub peaks: Vec<(f32, f32)>,
    /// Average level in dB relative to full scale.
    pub rms_db: f32,
    /// `SPEC_W * SPEC_H` levels, top row is the highest frequency. 0 is
    /// -100 dB and 255 is full scale.
    pub spec: Vec<u8>,
}

impl Track {
    /// Decodes a file. Gives up with `None` once `wanted` says no, so that
    /// skipping through a list does not pile up whole songs in memory.
    pub fn load(path: &Path, wanted: impl Fn() -> bool) -> Option<Result<Self, String>> {
        match Self::decode(path, wanted) {
            Ok(track) => track.map(Ok),
            Err(error) => Some(Err(error)),
        }
    }

    fn decode(path: &Path, wanted: impl Fn() -> bool) -> Result<Option<Self>, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let decoder = Decoder::try_from(file).map_err(|e| e.to_string())?;
        let channels = usize::from(decoder.channels().get());
        let rate = decoder.sample_rate().get();
        let limit = MAX_SECONDS * rate as usize * channels;
        let mut samples = Vec::new();
        for s in decoder {
            if samples.len() >= limit {
                return Err("Previews stop at 30 minutes. The file can still be cleaned.".into());
            }
            if samples.len() % (1 << 16) == 0 && !wanted() {
                return Ok(None);
            }
            samples.push((s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16);
        }
        samples.truncate(samples.len() / channels * channels);
        if samples.is_empty() {
            return Err("There is no audio in this file.".into());
        }
        Ok(Some(Self::from_samples(samples, channels, rate)))
    }

    fn from_samples(samples: Vec<i16>, channels: usize, rate: u32) -> Self {
        let peaks = peaks(&samples, channels);
        let spec = spectrogram(&samples, channels);
        let power: f64 = samples.iter().map(|&s| f64::from(s).powi(2)).sum();
        let mean = power / samples.len() as f64 / f64::from(i16::MAX).powi(2);
        Self {
            rms_db: 10.0 * mean.max(1e-12).log10() as f32,
            samples: Arc::new(samples),
            channels,
            rate,
            peaks,
            spec,
        }
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }

    pub fn nyquist(&self) -> f32 {
        self.rate as f32 / 2.0
    }
}

pub fn level_to_db(level: u8) -> f32 {
    FLOOR_DB * (1.0 - f32::from(level) / 255.0)
}

fn mono(samples: &[i16], channels: usize, frame: usize) -> f32 {
    let at = frame * channels;
    let sum: f32 = samples[at..at + channels]
        .iter()
        .map(|&s| f32::from(s))
        .sum();
    sum / channels as f32 / f32::from(i16::MAX)
}

fn peaks(samples: &[i16], channels: usize) -> Vec<(f32, f32)> {
    let frames = samples.len() / channels;
    (0..SPEC_W)
        .map(|x| {
            let from = x * frames / SPEC_W;
            let to = ((x + 1) * frames / SPEC_W).max(from + 1).min(frames);
            (from..to)
                .map(|i| mono(samples, channels, i))
                .fold((0.0f32, 0.0f32), |(lo, hi), v| (lo.min(v), hi.max(v)))
        })
        .collect()
}

fn spectrogram(samples: &[i16], channels: usize) -> Vec<u8> {
    let frames = samples.len() / channels;
    let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT);
    let window: Vec<f32> = (0..FFT)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT as f32).cos())
        .collect();
    // A full-scale sine peaks at FFT / 4 with a Hann window.
    let scale = (4.0 / FFT as f32).powi(2);
    let bins_per_row = FFT / 2 / SPEC_H;
    // Average a few windows per column so that long files are sampled fairly.
    let passes = (frames / SPEC_W / FFT).clamp(1, 4);

    let mut out = vec![0u8; SPEC_W * SPEC_H];
    let mut buf = vec![Complex::default(); FFT];
    let mut power = vec![0.0f32; FFT / 2];
    for x in 0..SPEC_W {
        power.fill(0.0);
        for pass in 0..passes {
            let at = (x as f64 + (pass as f64 + 0.5) / passes as f64) / SPEC_W as f64;
            let start = (at * frames as f64) as isize - FFT as isize / 2;
            for (i, c) in buf.iter_mut().enumerate() {
                let frame = start + i as isize;
                let v = if (0..frames as isize).contains(&frame) {
                    mono(samples, channels, frame as usize)
                } else {
                    0.0
                };
                *c = Complex::new(v * window[i], 0.0);
            }
            fft.process(&mut buf);
            for (p, c) in power.iter_mut().zip(&buf) {
                *p += c.norm_sqr() * scale / passes as f32;
            }
        }
        for (row, bins) in power.chunks(bins_per_row).enumerate() {
            let peak = bins.iter().copied().fold(1e-12f32, f32::max);
            let level = 1.0 - 10.0 * peak.log10() / FLOOR_DB;
            out[(SPEC_H - 1 - row) * SPEC_W + x] = (level.clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_lands_on_its_frequency_and_level() {
        let rate = 48_000;
        let samples = (0..rate * 2)
            .map(|i| {
                let t = i as f32 / rate as f32;
                ((std::f32::consts::TAU * 12_000.0 * t).sin() * 32_767.0) as i16
            })
            .collect();
        let track = Track::from_samples(samples, 1, rate);
        let column: Vec<u8> = (0..SPEC_H).map(|y| track.spec[y * SPEC_W + 600]).collect();
        let loudest = (0..SPEC_H).max_by_key(|&y| column[y]).unwrap();
        // 12 kHz is half of Nyquist, so the middle row.
        assert!(loudest.abs_diff(SPEC_H / 2) <= 1, "row {loudest}");
        assert!(level_to_db(column[loudest]) > -1.0);
        assert!(level_to_db(column[20]) < -80.0);
        assert!((track.seconds() - 2.0).abs() < 1e-9);
    }
}
