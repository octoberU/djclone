//! Lists the sounds a project needs and how to fit them.

use djc_edit::mix::{Fit, Part, Sound};
use djc_edit::{Project, inside};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// Drums, bass, vocals and other for each song, once they are separated.
pub type StemFiles = Vec<Option<[PathBuf; 4]>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub sound: Sound,
    pub file: PathBuf,
    /// Recording that the loudness gain is computed from. `None` for samples, which are played as they are.
    pub level: Option<PathBuf>,
    pub fit: Fit,
    pub keep_pitch: bool,
    pub semitones: i32,
}

impl Want {
    /// Whether the file needs no stretching or pitch shift.
    pub(crate) fn plain(&self) -> bool {
        self.semitones == 0 && self.fit.knots.windows(2).all(|w| ((w[1].1 - w[0].1) - (w[1].0 - w[0].0)).abs() < 1e-6)
    }

    /// Whether the result made for `other` can be reused. The position of the first bar does not matter.
    pub(crate) fn same_sound(&self, other: &Want) -> bool {
        self.file == other.file
            && self.fit.knots == other.fit.knots
            && (self.keep_pitch, self.semitones) == (other.keep_pitch, other.semitones)
    }

    /// Cache file name, a hash of everything that affects the result.
    pub(crate) fn key(&self) -> String {
        // Increase this when the same input gives a different result.
        const VERSION: u32 = 1;
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
        // Song folders get renamed, so only the last two parts of the path count.
        let name = |p: &Path| {
            p.components().rev().take(2).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>()
        };
        (VERSION, name(&self.file), size(&self.file), self.keep_pitch, self.semitones).hash(&mut h);
        self.fit.knots.iter().for_each(|k| (k.0.to_bits(), k.1.to_bits()).hash(&mut h));
        format!("{:016x}", h.finish())
    }
}

/// FNV-1a. The hashes are stored on disk, and the hashers in std may change between versions.
pub(crate) struct Fnv(pub u64);

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0 = bytes.iter().fold(self.0, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    }
}

/// Every sound used by a clip, once. Stems that are not separated yet are left out.
pub fn wanted(project: &Project, dir: &Path, stems: &StemFiles) -> Vec<Want> {
    wanted_with(project, dir, stems, [])
}

/// The same with sounds that no clip uses yet.
pub fn wanted_with(
    project: &Project,
    dir: &Path,
    stems: &StemFiles,
    more: impl IntoIterator<Item = Sound>,
) -> Vec<Want> {
    let Some(mix) = &project.mix else { return vec![] };
    let mut sounds: Vec<Sound> = vec![];
    for sound in mix.clips().map(|c| c.sound).chain(more) {
        if !sounds.contains(&sound) {
            sounds.push(sound);
        }
    }
    let want = |sound: Sound| {
        Some(match sound {
            Sound::Song(v) => {
                let source = project.sources.get(v.song)?;
                let recording = inside(dir, &source.file)?;
                let file = match v.part {
                    Part::Full => recording.clone(),
                    part => stems.get(v.song)?.as_ref()?[part as usize - 1].clone(),
                };
                Want {
                    sound,
                    file,
                    level: Some(recording),
                    fit: source.fit(mix.bpm),
                    keep_pitch: source.keep_pitch,
                    semitones: source.key
                        + if v.part == Part::Vocals { project.vocal_shift(v.song).unwrap_or(0) } else { 0 },
                }
            }
            Sound::Sample(i) => {
                let sample = mix.samples.get(i)?;
                let end = sample.length.max(0.001);
                Want {
                    sound,
                    file: inside(dir, &sample.file)?,
                    level: None,
                    fit: Fit { knots: vec![(0.0, 0.0), (end, end)], first_bar: 0.0 },
                    keep_pitch: true,
                    semitones: 0,
                }
            }
        })
    };
    sounds.into_iter().filter_map(want).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Temp, mixed};
    use djc_edit::Vocals;

    #[test]
    fn only_the_vocals_are_moved() {
        let t = Temp::new("vocals");
        let (mut p, dir) = mixed(&t, 120.0, 120.0);
        p.split(0);
        (p.sources[0].key, p.sources[0].vocals) = (1, Vocals::By(-3));
        let stems = vec![Some([0, 1, 2, 3].map(|i| PathBuf::from(format!("{i}.clip")))), None];
        let wants = wanted(&p, &dir, &stems);
        assert_eq!(wants.len(), 5);
        for w in wants {
            let Sound::Song(v) = w.sound else { panic!() };
            let semitones = match (v.song, v.part) {
                (0, Part::Vocals) => -2,
                (0, _) => 1,
                _ => 0,
            };
            assert_eq!(w.semitones, semitones, "{v:?}");
        }
    }
}
