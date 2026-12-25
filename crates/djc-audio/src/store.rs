//! Uncompressed clips on disk, for caches. 16 bits scaled to the peak, so samples above 1.0 are not clipped.

use crate::Clip;
use std::io::{self, Read, Write};
use std::path::Path;

const MAGIC: &[u8; 4] = b"DJC1";

impl Clip {
    /// Writes to a `.part` file first and renames it.
    pub fn store(&self, path: &Path) -> io::Result<()> {
        let peak = self.frames.iter().flatten().fold(0f32, |m, v| m.max(v.abs())).max(1e-6);
        let mut bytes = Vec::with_capacity(20 + self.frames.len() * 4);
        bytes.extend(MAGIC);
        bytes.extend(self.rate.to_le_bytes());
        bytes.extend((self.frames.len() as u64).to_le_bytes());
        bytes.extend(peak.to_le_bytes());
        let k = i16::MAX as f32 / peak;
        self.frames.iter().flatten().for_each(|v| bytes.extend(((v * k).round() as i16).to_le_bytes()));
        let part = path.with_extension("part");
        std::fs::File::create(&part)?.write_all(&bytes)?;
        std::fs::rename(&part, path)
    }

    pub fn restore(path: &Path) -> io::Result<Self> {
        let mut bytes = vec![];
        std::fs::File::open(path)?.read_to_end(&mut bytes)?;
        let broken = || io::Error::new(io::ErrorKind::InvalidData, "not a stored clip");
        let (head, data) = bytes.split_at_checked(20).ok_or_else(broken)?;
        let word = |i: usize| -> [u8; 4] { std::array::from_fn(|k| head[i + k]) };
        let frames = u64::from_le_bytes(std::array::from_fn(|k| head[8 + k]));
        if word(0) != *MAGIC || u64::try_from(data.len()) != Ok(frames.saturating_mul(4)) {
            return Err(broken());
        }
        let k = f32::from_le_bytes(word(16)) / i16::MAX as f32;
        let frames = data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| [i16::from_le_bytes([b[0], b[1]]) as f32 * k, i16::from_le_bytes([b[2], b[3]]) as f32 * k])
            .collect();
        Ok(Self { rate: u32::from_le_bytes(word(4)), frames })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_clips_come_back_loud_as_they_were() {
        let path = std::env::temp_dir().join(format!("djc-store-{}.clip", std::process::id()));
        let clip = Clip { rate: 44_100, frames: (0..1000).map(|i| [(i as f32 * 0.1).sin() * 1.7, -0.2]).collect() };
        clip.store(&path).unwrap();
        let back = Clip::restore(&path).unwrap();
        assert_eq!((back.rate, back.frames.len()), (44_100, 1000));
        assert!(
            back.frames.iter().zip(&clip.frames).all(|(a, b)| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4)
        );
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert!(Clip::restore(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
