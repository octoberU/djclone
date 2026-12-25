//! The sounds of the game in one file. Their license allows them in a game, but not as audio files that anyone can copy
//! out of it, so the contents are scrambled. That is no protection against somebody who reads this code.

use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::path::Path;

const MAGIC: &[u8; 8] = b"DJCSND01";

/// Files by name, such as `sfx/star.wav`.
#[derive(Default)]
pub struct Pack(BTreeMap<String, Vec<u8>>);

impl Pack {
    /// Where the game keeps it, in its folder.
    pub const FILE: &str = "assets/sounds.bin";

    pub fn new(files: impl IntoIterator<Item = (String, Vec<u8>)>) -> Self {
        Self(files.into_iter().collect())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let load = || Self::from_bytes(std::fs::read(path)?);
        load().with_context(|| path.display().to_string())
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.0.get(name).map(Vec::as_slice)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for (name, data) in &self.0 {
            for part in [name.as_bytes(), data] {
                out.extend((part.len() as u32).to_le_bytes());
                out.extend(part);
            }
        }
        scramble(&mut out[MAGIC.len()..]);
        out
    }

    fn from_bytes(mut bytes: Vec<u8>) -> Result<Self> {
        ensure!(bytes.starts_with(MAGIC), "not a sound pack");
        scramble(&mut bytes[MAGIC.len()..]);
        let mut rest = &bytes[MAGIC.len()..];
        let mut next = || -> Result<Option<Vec<u8>>> {
            if rest.is_empty() {
                return Ok(None);
            }
            let (size, after) = rest.split_first_chunk::<4>().context("the sound pack is cut off")?;
            let size = u32::from_le_bytes(*size) as usize;
            let (part, after) = after.split_at_checked(size).context("the sound pack is cut off")?;
            rest = after;
            Ok(Some(part.to_vec()))
        };
        let mut files = BTreeMap::new();
        while let Some(name) = next()? {
            files.insert(String::from_utf8(name)?, next()?.context("the sound pack is cut off")?);
        }
        Ok(Self(files))
    }
}

/// Doing it twice restores the bytes.
fn scramble(bytes: &mut [u8]) {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    for block in bytes.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        block.iter_mut().zip(state.to_le_bytes()).for_each(|(b, k)| *b ^= k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_come_back_and_cannot_be_seen_inside() {
        let sound = b"RIFF....WAVEfmt and so on".to_vec();
        let pack = Pack::new([("sfx/star.wav".into(), sound.clone()), ("music/a.json".into(), vec![])]);
        let bytes = pack.to_bytes();
        assert!(!bytes.windows(4).any(|w| w == b"RIFF" || w == b"star"));
        let back = Pack::from_bytes(bytes.clone()).unwrap();
        assert_eq!(back.names().collect::<Vec<_>>(), ["music/a.json", "sfx/star.wav"]);
        assert_eq!(back.get("sfx/star.wav"), Some(&sound[..]));
        assert_eq!(back.get("sfx/slam.wav"), None);
        assert!(Pack::from_bytes(bytes[..bytes.len() - 1].to_vec()).is_err());
        assert!(Pack::from_bytes(b"something else".to_vec()).is_err());
    }
}
