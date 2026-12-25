//! Packs the sounds that `tools/menu_sounds.py` makes into the one file that the game reads.

use anyhow::{Context, Result, ensure};
use djc_audio::Pack;
use std::path::Path;

pub fn pack() -> Result<()> {
    let from = Path::new("sounds");
    let mut files = vec![];
    for part in ["sfx", "music"] {
        let folder = from.join(part);
        for e in std::fs::read_dir(&folder).with_context(|| folder.display().to_string())? {
            let e = e?;
            files.push((format!("{part}/{}", e.file_name().to_string_lossy()), std::fs::read(e.path())?));
        }
    }
    ensure!(!files.is_empty(), "there are no sounds in {}", from.display());
    println!("{} files in {}", files.len(), Pack::FILE);
    Ok(std::fs::write(Pack::FILE, Pack::new(files).to_bytes())?)
}
