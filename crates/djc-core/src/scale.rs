use serde::{Deserialize, Serialize};

/// The seven notes a song uses: those of a major key, and of the minor key that shares them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scale {
    /// First note of the major key, 0 (C) to 11 (B).
    pub major: u8,
    /// False if it was hard to tell.
    pub sure: bool,
}

const NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
/// Semitones a singer may be moved to share all notes instead of all but one. More starts to sound unnatural.
const WORTH: i32 = 3;

impl Scale {
    /// Like "D major or B minor".
    pub fn name(self) -> String {
        let minor = NAMES[(self.major as usize + 9) % 12];
        format!("{} major or {} minor", NAMES[self.major as usize % 12], minor)
    }

    /// Semitones to move a voice in this scale so that it fits one that is `apart` semitones above it. At most 3,
    /// because a key a fifth away has only one different note and is often much closer.
    pub fn shift(apart: i32) -> i32 {
        let cost = |by: i32| match (apart - by).rem_euclid(12) {
            0 => Some(by.abs()),
            5 | 7 => Some(by.abs() + WORTH),
            _ => None,
        };
        (-6..=6).filter_map(|by| Some((cost(by)?, by.abs(), by))).min().map_or(0, |(_, _, by)| by)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_take_the_shortest_way() {
        let shifts: Vec<i32> = (0..12).map(Scale::shift).collect();
        assert_eq!(shifts, [0, 1, 2, 3, -1, 0, -1, 0, 1, -3, -2, -1]);
        assert!((-30..30).all(|apart| Scale::shift(apart) == shifts[apart.rem_euclid(12) as usize]));
    }

    #[test]
    fn relative_keys_have_the_right_names() {
        assert_eq!(Scale { major: 0, sure: true }.name(), "C major or A minor");
        assert_eq!(Scale { major: 2, sure: true }.name(), "D major or B minor");
    }
}
