//! Minimal zip reader and writer. Reads stored and deflated entries, and the zip64 records.

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const END64_AT: u32 = 0x0706_4b50;
/// Limit per entry, so that a damaged or hostile file cannot use up all memory.
const LARGEST: u64 = 2 << 30;
/// Flag bit: the name is UTF-8.
const UTF8: u16 = 1 << 11;

fn bad(what: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidData, what.into())
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    /// 0 is stored, 8 is deflated.
    method: u16,
    locked: bool,
    crc: u32,
    packed: u64,
    size: u64,
    at: u64,
}

/// An open zip file. Only the central directory is kept in memory.
#[derive(Debug)]
pub struct Archive {
    path: PathBuf,
    /// By lowercase name with forward slashes, since names ignore case on Windows.
    entries: BTreeMap<String, Entry>,
}

/// Reads the little-endian fields of a record in order.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or_else(|| bad("the zip file is cut off"))?;
        self.0 = rest;
        Ok(*head)
    }
    fn u16(&mut self) -> Result<u16> {
        self.take().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Result<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Result<u64> {
        self.take().map(u64::from_le_bytes)
    }
    fn bytes(&mut self, n: usize) -> Result<&[u8]> {
        let (head, rest) = self.0.split_at_checked(n).ok_or_else(|| bad("the zip file is cut off"))?;
        self.0 = rest;
        Ok(head)
    }
}

fn read_at(file: &mut File, at: u64, n: usize) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = vec![0; n];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Start, size and entry count of the central directory.
fn contents(file: &mut File) -> Result<(u64, u64, u64)> {
    let length = file.metadata()?.len();
    // The end record is 22 bytes plus a comment of up to 65,535.
    let tail = length.min(22 + 65_535);
    let bytes = read_at(file, length - tail, tail as usize)?;
    let mark = END.to_le_bytes();
    let i = (0..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| bytes[i..].starts_with(&mark))
        .ok_or_else(|| bad("this is not a complete zip file"))?;
    let mut f = Fields(&bytes[i + 10..]);
    let (count, size, at) = (f.u16()?, f.u32()?, f.u32()?);
    if count != u16::MAX && size != u32::MAX && at != u32::MAX {
        return Ok((at as u64, size as u64, count as u64));
    }
    // Zip64: a locator in front of the end record gives the position of the 64-bit one.
    let Some(note) = i.checked_sub(20).map(|j| &bytes[j..i]).filter(|n| n.starts_with(&END64_AT.to_le_bytes())) else {
        return Ok((at as u64, size as u64, count as u64));
    };
    let record = read_at(file, Fields(&note[8..]).u64()?, 56)?;
    if !record.starts_with(&END64.to_le_bytes()) {
        return Err(bad("the zip file is damaged"));
    }
    let mut f = Fields(&record[32..]);
    let (count, size, at) = (f.u64()?, f.u64()?, f.u64()?);
    Ok((at, size, count))
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let (at, size, count) = contents(&mut file)?;
        if size > file.metadata()?.len() {
            return Err(bad("the zip file is damaged"));
        }
        let table = read_at(&mut file, at, size as usize)?;
        let mut f = Fields(&table);
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            if f.u32()? != CENTRAL {
                return Err(bad("the zip file is damaged"));
            }
            f.bytes(4)?;
            let (flags, method) = (f.u16()?, f.u16()?);
            f.bytes(4)?;
            let (crc, packed, size) = (f.u32()?, f.u32()?, f.u32()?);
            let (name, extra, comment) = (f.u16()?, f.u16()?, f.u16()?);
            f.bytes(8)?;
            let at = f.u32()?;
            let name = f.bytes(name as usize)?;
            // Not UTF-8 means some old code page. Only the ASCII part is the same in all of them.
            let name = match std::str::from_utf8(name) {
                Ok(n) => n.to_owned(),
                Err(_) => name.iter().map(|&b| if b < 128 { b as char } else { '_' }).collect(),
            };
            let mut e = Entry {
                name: name.replace('\\', "/"),
                method,
                locked: flags & 1 != 0,
                crc,
                packed: packed as u64,
                size: size as u64,
                at: at as u64,
            };
            let mut extra = Fields(f.bytes(extra as usize)?);
            while extra.0.len() >= 4 {
                let (kind, n) = (extra.u16()?, extra.u16()?);
                let Ok(body) = extra.bytes(n as usize) else { break };
                if kind == 1 {
                    // Zip64 extra field: only the values that did not fit above, in this order.
                    let mut body = Fields(body);
                    for v in [&mut e.size, &mut e.packed, &mut e.at] {
                        if *v == u32::MAX as u64 {
                            *v = body.u64()?;
                        }
                    }
                }
            }
            f.bytes(comment as usize)?;
            if !e.name.ends_with('/') {
                entries.insert(e.name.to_lowercase(), e);
            }
        }
        Ok(Self { path: path.into(), entries })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Full names, including folders.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.values().map(|e| e.name.as_str())
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.contains_key(&key(name))
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        self.read_up_to(name, LARGEST)
    }

    pub fn read_up_to(&self, name: &str, limit: u64) -> Result<Vec<u8>> {
        let e = self
            .entries
            .get(&key(name))
            .ok_or_else(|| Error::new(ErrorKind::NotFound, format!("{name} is not in the zip file")))?;
        if e.locked {
            return Err(bad("the zip file has a password"));
        }
        if e.size > limit || e.packed > limit {
            return Err(bad(format!("{name} is too large")));
        }
        let mut file = File::open(&self.path)?;
        let head = read_at(&mut file, e.at, 30)?;
        if !head.starts_with(&LOCAL.to_le_bytes()) {
            return Err(bad("the zip file is damaged"));
        }
        // The extra field here can differ in length from the one in the central directory.
        let mut f = Fields(&head[26..]);
        let skip = f.u16()? as i64 + f.u16()? as i64;
        file.seek(SeekFrom::Current(skip))?;
        let packed = file.take(e.packed);
        let mut bytes = Vec::with_capacity(e.size.min(64 << 20) as usize);
        match e.method {
            0 => packed.take(e.size + 1).read_to_end(&mut bytes)?,
            8 => DeflateDecoder::new(std::io::BufReader::new(packed)).take(e.size + 1).read_to_end(&mut bytes)?,
            other => return Err(bad(format!("{name} is compressed in a way this game cannot read (method {other})"))),
        };
        if bytes.len() as u64 != e.size || crc32fast::hash(&bytes) != e.crc {
            return Err(bad(format!("{name} is damaged")));
        }
        Ok(bytes)
    }
}

fn key(name: &str) -> String {
    name.replace('\\', "/").to_lowercase()
}

/// Writes to a `.tmp` file, which gets its real name in [`Packer::finish`].
pub struct Packer {
    path: PathBuf,
    temp: PathBuf,
    file: Option<File>,
    table: Vec<u8>,
    count: u16,
    at: u64,
}

impl Packer {
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        Ok(Self { path: path.into(), file: Some(File::create(&temp)?), temp, table: vec![], count: 0, at: 0 })
    }

    /// `squeeze` deflates it. Not worth it for audio that is compressed already.
    pub fn add(&mut self, name: &str, bytes: &[u8], squeeze: bool) -> Result<()> {
        self.file(name, bytes, squeeze, 0)
    }

    /// Unpacked on Linux, it can be started.
    pub fn add_program(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        self.file(name, bytes, true, 0o100755 << 16)
    }

    fn file(&mut self, name: &str, bytes: &[u8], squeeze: bool, attributes: u32) -> Result<()> {
        let crc = crc32fast::hash(bytes);
        let packed = if squeeze {
            let mut e = DeflateEncoder::new(vec![], flate2::Compression::default());
            e.write_all(bytes)?;
            Some(e.finish()?).filter(|p| p.len() < bytes.len())
        } else {
            None
        };
        let body = packed.as_deref().unwrap_or(bytes);
        self.entry(name, if packed.is_some() { 8 } else { 0 }, crc, body, bytes.len(), attributes)
    }

    /// Only needed for empty folders.
    pub fn add_folder(&mut self, name: &str) -> Result<()> {
        self.entry(&format!("{}/", name.trim_end_matches('/')), 0, 0, &[], 0, 0x10)
    }

    /// `attributes` are 0x10 for folders, and the rights on Linux in the upper half.
    fn entry(&mut self, name: &str, method: u16, crc: u32, body: &[u8], size: usize, attributes: u32) -> Result<()> {
        let large = |_| Error::other("the zip file would be larger than 4 GB");
        let (at, packed, size) = (
            u32::try_from(self.at).map_err(large)?,
            u32::try_from(body.len()).map_err(large)?,
            u32::try_from(size).map_err(large)?,
        );
        // Version 2.0, flags, method, time, date. The date is always 1 January 2026, so that the same song gives
        // the same bytes.
        let mut common = vec![];
        for v in [20, UTF8, method, 0, (46 << 9) | (1 << 5) | 1] {
            common.extend(v.to_le_bytes());
        }
        for v in [crc, packed, size] {
            common.extend(v.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0; 2]);

        let mut head = LOCAL.to_le_bytes().to_vec();
        head.extend(&common);
        head.extend(name.as_bytes());
        let file = self.file.as_mut().expect("open until it is finished");
        file.write_all(&head)?;
        file.write_all(body)?;
        self.at += (head.len() + body.len()) as u64;

        self.table.extend(CENTRAL.to_le_bytes());
        // The rights only count if the file comes from Unix (3).
        let system = if attributes >> 16 != 0 { 3 << 8 } else { 0u16 };
        self.table.extend((system | 20).to_le_bytes());
        self.table.extend(&common);
        // Comment length, disk, internal attributes.
        self.table.extend([0; 6]);
        self.table.extend(attributes.to_le_bytes());
        self.table.extend(at.to_le_bytes());
        self.table.extend(name.as_bytes());
        self.count = self.count.checked_add(1).ok_or_else(|| Error::other("too many files for one zip file"))?;
        Ok(())
    }

    /// Replaces an older file with this name.
    pub fn finish(mut self) -> Result<()> {
        let at = u32::try_from(self.at).map_err(|_| Error::other("the zip file would be larger than 4 GB"))?;
        let mut end = std::mem::take(&mut self.table);
        let size = end.len() as u32;
        end.extend(END.to_le_bytes());
        end.extend([0; 4]);
        end.extend(self.count.to_le_bytes());
        end.extend(self.count.to_le_bytes());
        end.extend(size.to_le_bytes());
        end.extend(at.to_le_bytes());
        end.extend([0; 2]);
        let file = self.file.as_mut().expect("open until it is finished");
        file.write_all(&end)?;
        file.sync_all()?;
        // Windows cannot rename an open file.
        self.file = None;
        std::fs::rename(&self.temp, &self.path).inspect_err(|_| _ = std::fs::remove_file(&self.temp))
    }
}

impl Drop for Packer {
    fn drop(&mut self) {
        // `finish` was not called.
        if self.file.take().is_some() {
            _ = std::fs::remove_file(&self.temp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("djc-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn what_goes_in_comes_out() {
        let path = temp("a.zip");
        let noise: Vec<u8> = (0..70_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let text = "the same words again and again. ".repeat(500);
        let mut p = Packer::create(&path).unwrap();
        p.add("Song/song.json", text.as_bytes(), true).unwrap();
        p.add("Song/夏 ✓.flac", &noise, false).unwrap();
        p.add("Song/noise.bin", &noise, true).unwrap();
        p.add("Song/empty", &[], true).unwrap();
        p.add_folder("Empty").unwrap();
        assert!(!path.exists(), "not before it is complete");
        p.finish().unwrap();
        let a = Archive::open(&path).unwrap();
        assert_eq!(a.names().count(), 4);
        assert_eq!(a.read("song/SONG.json").unwrap(), text.as_bytes());
        assert_eq!(a.read("Song\\夏 ✓.flac").unwrap(), noise);
        assert_eq!(a.read("Song/noise.bin").unwrap(), noise);
        assert!(a.read("Song/empty").unwrap().is_empty());
        assert_eq!(a.read("Song/none").unwrap_err().kind(), ErrorKind::NotFound);
        assert!((std::fs::metadata(&path).unwrap().len() as usize) < noise.len() * 2 + 2000);
    }

    #[test]
    fn damage_is_noticed() {
        let path = temp("b.zip");
        let mut p = Packer::create(&path).unwrap();
        p.add("a.txt", &[7; 5000], false).unwrap();
        p.finish().unwrap();
        let good = std::fs::read(&path).unwrap();
        let mut hurt = good.clone();
        hurt[2000] ^= 1;
        std::fs::write(&path, &hurt).unwrap();
        assert!(Archive::open(&path).unwrap().read("a.txt").unwrap_err().to_string().contains("damaged"));
        // Cut off or changed anywhere, it must not panic.
        for n in (0..good.len()).step_by(37) {
            std::fs::write(&path, &good[..n]).unwrap();
            assert!(Archive::open(&path).is_err(), "cut at {n}");
        }
        for i in good.len() - 90..good.len() {
            let mut hurt = good.clone();
            hurt[i] = hurt[i].wrapping_add(91);
            std::fs::write(&path, &hurt).unwrap();
            if let Ok(a) = Archive::open(&path) {
                _ = a.read("a.txt");
            }
        }
        let other = temp("c.zip");
        let mut p = Packer::create(&other).unwrap();
        p.add("x", b"x", false).unwrap();
        let half = p.temp.clone();
        drop(p);
        assert!(!other.exists() && !half.exists());
    }
}
