//! Replay files: four letters, a version and the compressed steps.

use crate::{ScoreEntry, SongError};
use djc_core::Replay;
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use std::io::{Read, Write};
use std::path::Path;

const MAGIC: &[u8; 4] = b"DJCR";
const VERSION: u8 = 1;
const EXTENSION: &str = ".replay";
/// Far more than the longest song needs, compressed or not.
const LARGEST: u64 = 16 << 20;

/// The scoreboard can be edited by hand, so a name in it must not lead out of the folder.
pub fn is_name(name: &str) -> bool {
    name.strip_suffix(EXTENSION)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// Returns the name of the new file.
pub fn save(dir: &Path, chart: u64, entry: &ScoreEntry, replay: &Replay) -> Result<String, SongError> {
    let base = format!("{chart:016x}-{}-{}", entry.when, entry.score);
    let names = std::iter::once(format!("{base}{EXTENSION}")).chain((2..).map(|i| format!("{base}-{i}{EXTENSION}")));
    let name = names.into_iter().find(|n| !dir.join(n).exists()).expect("there are endless names");
    let path = dir.join(&name);
    let write = || {
        std::fs::create_dir_all(dir)?;
        let mut out = MAGIC.to_vec();
        out.push(VERSION);
        let mut e = DeflateEncoder::new(out, Compression::best());
        e.write_all(&replay.to_bytes())?;
        let temp = path.with_extension("replay.tmp");
        std::fs::write(&temp, e.finish()?)?;
        std::fs::rename(&temp, &path)
    };
    write().map_err(|source| SongError::Io { path: path.clone(), source })?;
    Ok(name)
}

pub fn load(path: &Path) -> Result<Replay, SongError> {
    let io = |source| SongError::Io { path: path.into(), source };
    let mut file = vec![];
    std::fs::File::open(path).map_err(io)?.take(LARGEST).read_to_end(&mut file).map_err(io)?;
    let packed = match file.strip_prefix(MAGIC).and_then(|f| f.split_first()) {
        Some((&VERSION, packed)) => packed,
        Some(_) => return Err(SongError::invalid(path, "made by another version of the game")),
        None => return Err(SongError::invalid(path, "not a replay")),
    };
    let mut bytes = vec![];
    DeflateDecoder::new(packed).take(LARGEST).read_to_end(&mut bytes).map_err(io)?;
    Replay::from_bytes(&bytes).ok_or_else(|| SongError::invalid(path, "the replay is damaged"))
}
