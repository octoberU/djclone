//! A read-only index of the two PS3 layouts. All ranges are relative to the original ISO.
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const BLOCK: u64 = 2048;
const LIMIT: u64 = 4 << 20;

#[derive(Clone, Copy, Debug)]
pub(super) struct Range {
    pub offset: u64,
    pub size: u64,
}

impl Range {
    fn read(self, file: &mut File) -> Result<Vec<u8>> {
        ensure!(self.size <= LIMIT, "disc directory or metadata too large");
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = vec![0; self.size as usize];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn iso(record: &[u8]) -> Self {
        let field = |i| u32::from_le_bytes(record[i..i + 4].try_into().unwrap()) as u64;
        Self { offset: BLOCK * field(2), size: field(10) }
    }
}

pub(super) struct Image {
    file: File,
    files: HashMap<String, Range>,
    nodes: HashMap<u32, Range>,
}

impl Image {
    pub fn open(path: &Path) -> Result<Self> {
        let mut image = Self { file: File::open(path)?, files: HashMap::new(), nodes: HashMap::new() };
        // The primary directory on DJ Hero omits the deeply nested charts. Prefer Joliet.
        let mut root = None;
        for block in 16..48 {
            let desc = Range { offset: block * BLOCK, size: BLOCK }.read(&mut image.file)?;
            ensure!(&desc[1..6] == b"CD001", "no ISO 9660 volume");
            match desc[0] {
                1 => root = Some((Range::iso(&desc[156..]), false)),
                2 if &desc[88..90] == b"%/" => {
                    root = Some((Range::iso(&desc[156..]), true));
                    break;
                }
                255 => break,
                _ => {}
            }
        }
        let (root, joliet) = root.context("no root directory")?;
        let mut budget = 32 << 20;
        image.walk(root, "", joliet, &mut budget)?;
        if let Some(&img) = image.files.get("PS3/DISC0.IMG") {
            image.index_fsg(img)?;
        }
        Ok(image)
    }

    fn walk(&mut self, dir: Range, prefix: &str, joliet: bool, budget: &mut u64) -> Result<()> {
        *budget = budget.checked_sub(dir.size.max(BLOCK)).context("too many ISO directories")?;
        let bytes = dir.read(&mut self.file)?;
        for sector in bytes.chunks(BLOCK as usize) {
            let mut rest = sector;
            while let Some(&n) = rest.first().filter(|&&n| n != 0) {
                let (record, next) = rest.split_at_checked(n as usize).context("short ISO record")?;
                rest = next;
                ensure!(record.len() >= 34, "short ISO record");
                let raw = record.get(33..33 + record[32] as usize).context("short ISO filename")?;
                if raw.len() <= 1 {
                    continue;
                }
                let name = if joliet {
                    String::from_utf16_lossy(
                        &raw.as_chunks::<2>().0.iter().copied().map(u16::from_be_bytes).collect::<Vec<_>>(),
                    )
                } else {
                    String::from_utf8_lossy(raw).into_owned()
                };
                let path = format!("{prefix}{}", name.split(';').next().unwrap().to_ascii_uppercase());
                let range = Range::iso(record);
                if record[25] & 2 != 0 {
                    let sub = format!("{path}/");
                    let relevant = [
                        "PS3_GAME/USRDIR/COMMON/AUDIO/AUDIOTRACKS/",
                        "PS3_GAME/USRDIR/PS3/AUDIO/AUDIOTRACKS/",
                        "PS3_GAME/USRDIR/PS3/TEXT/",
                        "PS3_GAME/USRDIR/PS3/FAR/",
                    ];
                    if sub.matches('/').count() <= 10
                        && relevant.iter().any(|base| base.starts_with(&sub) || sub.starts_with(base))
                    {
                        self.walk(range, &sub, joliet, budget)?;
                    }
                } else if let Some(key) = path.strip_prefix("PS3_GAME/USRDIR/") {
                    // DISC0.IMG spans multiple consecutive ISO records on the retail disc.
                    if let Some(last) = self.files.get_mut(key) {
                        ensure!(last.offset + last.size == range.offset, "fragmented ISO file");
                        last.size += range.size;
                    } else {
                        self.files.insert(key.to_owned(), range);
                    }
                }
            }
        }
        Ok(())
    }

    // Format reference: maxton/GameArchives, Library/FSGIMG/FSGIMGPackage.cs.
    // The XML supplies the paths, so look up only their descriptors, without expanding the tree.
    fn index_fsg(&mut self, img: Range) -> Result<()> {
        ensure!(img.offset + img.size <= self.file.metadata()?.len(), "truncated DISC0.IMG");
        let header = Range { size: 56, ..img }.read(&mut self.file)?;
        ensure!(header.starts_with(b"FSG-FILE-SYSTEM\0"), "unreadable DISC0.IMG");
        let base = be(&header[32..]) as u64;
        let count = be(&header[44..]) as usize;
        ensure!(base <= img.size && 56 + 8 * count <= base as usize, "invalid FSG index");
        let data = Range { size: base, ..img }.read(&mut self.file)?;
        for node in data[56..].as_chunks::<8>().0.iter().take(count) {
            let at = (be(&node[4..]) & 0xffffff) as usize;
            let desc = data.get(at..at + 8).context("invalid FSG descriptor")?;
            let offset = base + be(desc) as u64 * 1024;
            let size = be(&desc[4..]) as u64;
            ensure!(offset + size <= img.size, "invalid FSG range");
            self.nodes.insert(be(node), Range { offset: img.offset + offset, size });
        }
        Ok(())
    }

    pub fn sequel(&self) -> bool {
        !self.nodes.is_empty()
    }

    pub fn get(&self, path: &str) -> Option<Range> {
        if self.sequel() {
            let hash = path.bytes().fold(2166136261u32, |h, b| h.wrapping_mul(1677619) ^ b.to_ascii_uppercase() as u32);
            self.nodes.get(&hash).copied()
        } else {
            self.files.get(&format!("PS3/{path}")).or_else(|| self.files.get(&format!("COMMON/{path}"))).copied()
        }
    }

    pub fn bytes(&mut self, path: &str) -> Result<Vec<u8>> {
        let range = self.get(path).with_context(|| format!("missing {path}"))?;
        range.read(&mut self.file)
    }

    pub fn text(&mut self, path: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.bytes(path)?).into_owned())
    }

    /// Names of the files in a folder of the second game, in capitals. Other files are found by a hash of their path.
    pub fn list(&mut self, folder: &str) -> Vec<String> {
        self.entries(folder, b'F')
    }

    /// Names of the folders in it.
    pub fn folders(&mut self, folder: &str) -> Vec<String> {
        self.entries(folder, b'D')
    }

    fn entries(&mut self, folder: &str, kind: u8) -> Vec<String> {
        const LONGEST: u64 = 32 << 10;
        let Some(range) = self.get(folder).filter(|_| self.sequel()) else { return vec![] };
        // The size in the index is not that of the list, which ends with an empty name.
        let left = self.file.metadata().map_or(0, |m| m.len().saturating_sub(range.offset));
        let range = Range { size: left.min(LONGEST), ..range };
        let bytes = range.read(&mut self.file).unwrap_or_default();
        let names = bytes.split(|&b| b == 0).take_while(|n| !n.is_empty());
        names.filter_map(|n| n.strip_prefix(&[kind])).map(|n| String::from_utf8_lossy(n).to_ascii_uppercase()).collect()
    }
}

pub(super) fn be(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}
