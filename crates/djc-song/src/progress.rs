use crate::{Campaign, SongError, read_or_set_aside, write_json};
use djc_core::Difficulty;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The most stars that a mix was finished with on each difficulty.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(from = "Saved")]
struct Best(BTreeMap<Difficulty, u32>);

#[derive(Deserialize)]
#[serde(untagged)]
enum Saved {
    /// From before the difficulty was saved.
    Any(u32),
    Each(BTreeMap<Difficulty, u32>),
}

impl From<Saved> for Best {
    fn from(saved: Saved) -> Self {
        Self(match saved {
            Saved::Any(stars) => [(Difficulty::Easy, stars)].into(),
            Saved::Each(all) => all,
        })
    }
}

impl Best {
    /// On a difficulty or a harder one.
    fn on(&self, least: Difficulty) -> Option<u32> {
        self.0.range(least..).map(|b| *b.1).max()
    }
}

/// The stars earned in campaigns. They are separate from the scoreboard, which knows nothing about sets.
#[derive(Debug, Default)]
pub struct Progress {
    path: PathBuf,
    /// The file could not be opened, for example because another program has it open.
    unread: bool,
    /// By campaign and set, then by song. A battle is only in here once it is won.
    stars: BTreeMap<String, BTreeMap<String, Best>>,
}

impl Progress {
    /// A damaged file is renamed to `*.damaged-1.json`.
    pub fn open(path: &Path) -> Self {
        let mut progress = Self { path: path.into(), ..Self::default() };
        if path.exists() {
            match read_or_set_aside(path) {
                Ok(stars) => progress.stars = stars,
                Err(e) => {
                    log::error!("campaign progress could not be opened: {e}");
                    progress.unread = true;
                }
            }
        }
        progress
    }

    fn key(campaign: &Campaign, set: &str) -> String {
        format!("{}/{set}", campaign.id())
    }

    /// Stars of a mix on a difficulty or a harder one, if it was finished, and for a battle won.
    pub fn stars(&self, campaign: &Campaign, set: &str, song: &str, least: Difficulty) -> Option<u32> {
        self.stars.get(&Self::key(campaign, set))?.get(song)?.on(least)
    }

    /// All stars of a campaign as it is on the disc, earned on a difficulty or a harder one.
    pub fn total(&self, campaign: &Campaign, least: Difficulty) -> u32 {
        let sets = campaign.sets().map(|(_, set, _)| set);
        sets.flat_map(|s| s.mixes.iter().filter_map(|m| self.stars(campaign, &s.id, m, least))).sum()
    }

    /// Whether every mix of a set was finished, or won, on any difficulty.
    pub fn finished(&self, campaign: &Campaign, set: &str) -> bool {
        let done = |song: &String| self.stars(campaign, set, song, Difficulty::Easy).is_some();
        campaign.set(set).is_some_and(|s| s.mixes.iter().all(done))
    }

    /// Keeps the best result, and saves it. Returns whether it is better than before.
    pub fn add(
        &mut self,
        campaign: &Campaign,
        set: &str,
        song: &str,
        difficulty: Difficulty,
        stars: u32,
    ) -> Result<bool, SongError> {
        if self.unread {
            // Writing now would replace progress that was never read.
            self.stars = read_or_set_aside(&self.path)?;
            self.unread = false;
        }
        if self.stars(campaign, set, song, difficulty).is_some_and(|s| s >= stars) {
            return Ok(false);
        }
        self.stars
            .entry(Self::key(campaign, set))
            .or_default()
            .entry(song.into())
            .or_default()
            .0
            .insert(difficulty, stars);
        write_json(&self.path, &self.stars)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Club, Set, SetKind};

    /// A folder of its own for a test.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("djclone-progress-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn campaign() -> Campaign {
        let set = |id: &str, mixes: &[&str]| Set {
            id: id.into(),
            name: id.into(),
            needs: 0,
            kind: SetKind::Mixes,
            mixes: mixes.iter().map(|m| m.to_string()).collect(),
            opponent: None,
        };
        let sets = vec![set("a", &["one", "two"]), set("b", &["one"])];
        Campaign { game: 2, clubs: vec![Club { sets, ..Default::default() }], decks: vec![] }
    }

    #[test]
    fn the_best_stars_of_each_place_count_and_stay() {
        let dir = folder("stars");
        let path = dir.join("campaign.json");
        let (c, mut p) = (campaign(), Progress::open(&path));
        assert_eq!((p.total(&c, Difficulty::Easy), p.stars(&c, "a", "one", Difficulty::Easy)), (0, None));
        assert!(p.add(&c, "a", "one", Difficulty::Medium, 3).unwrap());
        assert!(!p.add(&c, "a", "one", Difficulty::Easy, 2).unwrap(), "a worse run changes nothing");
        assert!(p.add(&c, "a", "two", Difficulty::Medium, 0).unwrap(), "finished without a star is still finished");
        assert!(p.add(&c, "b", "one", Difficulty::Medium, 5).unwrap(), "the same mix in another set is its own place");
        assert!(p.add(&c, "gone", "one", Difficulty::Medium, 5).unwrap());
        let p = Progress::open(&path);
        assert_eq!(p.total(&c, Difficulty::Easy), 8, "sets that are not on the disc do not count");
        assert_eq!(p.stars(&c, "a", "two", Difficulty::Easy), Some(0));
        let first = Campaign { game: 1, ..campaign() };
        assert_eq!(p.total(&first, Difficulty::Easy), 0, "each game has its own");
        _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_set_is_finished_with_all_of_its_mixes() {
        let dir = folder("sets");
        let path = dir.join("campaign.json");
        // From before the difficulty was saved.
        std::fs::write(&path, r#"{"djh2/a": {"one": 3}}"#).unwrap();
        let (c, mut p) = (campaign(), Progress::open(&path));
        assert!(!p.finished(&c, "a") && !p.finished(&c, "gone"));
        p.add(&c, "a", "two", Difficulty::Expert, 0).unwrap();
        // Fewer stars than before, but on a harder difficulty.
        assert!(p.add(&c, "a", "one", Difficulty::Hard, 2).unwrap());
        let p = Progress::open(&path);
        assert!(p.finished(&c, "a"));
        let totals = Difficulty::ALL.map(|d| p.total(&c, d));
        assert_eq!(totals, [3, 2, 2, 0], "stars count for easier difficulties too");
        _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_is_kept() {
        let dir = folder("damaged");
        let path = dir.join("campaign.json");
        std::fs::write(&path, "{oops").unwrap();
        let mut p = Progress::open(&path);
        assert!(p.add(&campaign(), "a", "one", Difficulty::Medium, 1).unwrap());
        assert_eq!(std::fs::read_to_string(dir.join("campaign.damaged-1.json")).unwrap(), "{oops");
        _ = std::fs::remove_dir_all(dir);
    }
}
