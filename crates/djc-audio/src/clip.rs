use crate::sinc::Sinc;
use anyhow::{Context, Result, bail};
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

const RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;
const MAX_SECONDS: usize = 7200;

/// Decoded stereo audio.
#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub rate: u32,
    pub frames: Vec<[f32; 2]>,
}

impl Clip {
    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 / self.rate.max(1) as f64
    }

    pub fn load(path: &Path) -> Result<Self> {
        let kind = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        let load = || Self::from_stream(Box::new(std::fs::File::open(path)?), kind);
        load().with_context(|| format!("could not decode {}", path.display()))
    }

    /// `kind` is the file extension, as a hint.
    pub fn decode(bytes: Vec<u8>, kind: &str) -> Result<Self> {
        Self::from_stream(Box::new(std::io::Cursor::new(bytes)), kind)
    }

    fn from_stream(file: Box<dyn MediaSource>, kind: &str) -> Result<Self> {
        let stream = MediaSourceStream::new(file, Default::default());
        let mut hint = Hint::new();
        if !kind.is_empty() {
            hint.with_extension(kind);
        }
        let mut format = symphonia::default::get_probe().probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )?;
        let track = format.default_track(TrackType::Audio).context("file has no audio track")?;
        let id = track.id;
        let params = track.codec_params.as_ref().and_then(|p| p.audio()).context("unknown audio codec")?;
        let mut decoder =
            symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default())?;
        let mut clip = Clip::default();
        let mut buf: Vec<f32> = vec![];
        while let Some(packet) = format.next_packet()? {
            if packet.track_id != id {
                continue;
            }
            let decoded = match decoder.decode(&packet) {
                Ok(d) => d,
                // Skip damaged packets, as most players do.
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(e.into()),
            };
            let channels = decoded.num_planes();
            if clip.rate == 0 {
                clip.rate = decoded.spec().rate();
            }
            if !RATES.contains(&clip.rate) {
                bail!("a sample rate of {} Hz is not supported", clip.rate);
            }
            if channels == 0 || clip.rate != decoded.spec().rate() {
                bail!("audio format changes part-way through");
            }
            decoded.copy_to_vec_interleaved(&mut buf);
            clip.frames.extend(buf.chunks_exact(channels).map(|f| [f[0], f[1.min(channels - 1)]]));
            if clip.frames.len() > MAX_SECONDS * clip.rate as usize {
                bail!("longer than two hours");
            }
        }
        if clip.frames.is_empty() {
            bail!("file contains no audio");
        }
        Ok(clip)
    }

    /// Windowed sinc. Done while loading, so that the audio thread does not have to convert.
    pub fn resampled(self, rate: u32) -> Self {
        if rate == self.rate || self.rate == 0 || rate == 0 || self.frames.is_empty() {
            return self;
        }
        let step = self.rate as f64 / rate as f64;
        let sinc = Sinc::new(step);
        let frames =
            (0..(self.frames.len() as f64 / step) as usize).map(|i| sinc.at(&self.frames, i as f64 * step)).collect();
        Self { rate, frames }
    }

    /// Cubic interpolation at a fractional frame. Silent outside the clip.
    #[inline]
    pub fn sample(&self, pos: f64) -> [f32; 2] {
        let base = pos.floor();
        let t = (pos - base) as f32;
        let i = base as i64;
        let at = |i: i64| if i >= 0 { self.frames.get(i as usize).copied().unwrap_or_default() } else { [0.0; 2] };
        if t < 1e-4 {
            return at(i);
        }
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        std::array::from_fn(|k| {
            let (a, b, c, d) = (a[k], b[k], c[k], d[k]);
            b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_pitch_length_and_level() {
        let tone = |rate: u32| -> Clip {
            Clip {
                rate,
                frames: (0..rate)
                    .map(|i| [(i as f64 / rate as f64 * 1000.0 * std::f64::consts::TAU).sin() as f32; 2])
                    .collect(),
            }
        };
        let out = tone(44_100).resampled(48_000);
        let want = tone(48_000);
        assert!((out.seconds() - 1.0).abs() < 1e-3);
        let worst = (100..47_000).map(|i| (out.frames[i][0] - want.frames[i][0]).abs()).fold(0.0, f32::max);
        assert!(worst < 0.01, "worst error {worst}");
    }

    #[test]
    fn sampling_outside_is_silent() {
        let c = Clip { rate: 10, frames: vec![[1.0; 2]; 4] };
        assert_eq!(c.sample(-5.0), [0.0; 2]);
        assert_eq!(c.sample(2.0), [1.0; 2]);
        assert_eq!(c.sample(1e12), [0.0; 2]);
    }

    #[test]
    fn missing_and_garbage_files_are_errors() {
        assert!(Clip::load(Path::new("does-not-exist.flac")).is_err());
        let p = std::env::temp_dir().join("djc-garbage-test.mp3");
        std::fs::write(&p, b"this is not audio").unwrap();
        assert!(Clip::load(&p).is_err());
        _ = std::fs::remove_file(p);
    }
}
