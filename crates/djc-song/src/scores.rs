use crate::replays;
use crate::{SongError, read_json, write_json};
use djc_core::{Chart, Difficulty, Replay, Stats};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const KEEP: usize = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScoreEntry {
    pub player: String,
    pub score: u32,
    pub stars: u32,
    pub percent: f32,
    pub best_streak: u32,
    pub full_combo: bool,
    /// Unix seconds.
    pub when: u64,
    /// Name of the file with the replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<String>,
}

impl ScoreEntry {
    pub fn new(player: &str, stats: &Stats) -> Self {
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Self {
            player: player.into(),
            score: stats.score,
            stars: stats.stars,
            percent: stats.percent(),
            best_streak: stats.best_streak,
            full_combo: stats.full_combo(),
            when,
            replay: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Position on the board from 0, if it made the list.
    pub rank: Option<usize>,
    pub previous_best: Option<u32>,
    /// The score was saved, but its replay could not be.
    pub replay_lost: bool,
}

impl Placement {
    pub fn is_record(&self, score: u32) -> bool {
        score > 0 && self.previous_best.is_none_or(|b| score > b)
    }
}

/// FNV-1a hash of a chart, so that an edited chart gets a new board.
pub fn fingerprint(chart: &Chart) -> u64 {
    // Stem indicators have no input or score attached. Keep existing replays valid.
    let mut scoring;
    let chart = if chart.mix_green.is_empty() && chart.mix_blue.is_empty() {
        chart
    } else {
        scoring = chart.clone();
        scoring.mix_green.clear();
        scoring.mix_blue.clear();
        &scoring
    };
    let bytes = serde_json::to_vec(chart).unwrap_or_default();
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

#[derive(Debug, Default)]
pub struct ScoreBook {
    path: PathBuf,
    /// The file could not be opened, for example because another program has it open.
    unread: bool,
    boards: BTreeMap<String, Vec<ScoreEntry>>,
}

impl ScoreBook {
    /// A damaged file is renamed to `*.damaged-1.json`.
    pub fn open(path: &Path) -> Self {
        let mut book = Self { path: path.into(), ..Self::default() };
        if path.exists()
            && let Err(e) = book.read()
        {
            log::error!("scoreboard could not be opened: {e}");
            book.unread = true;
        }
        book
    }

    fn read(&mut self) -> Result<(), SongError> {
        match read_json(&self.path) {
            Ok(boards) => self.boards = boards,
            Err(e @ SongError::Json { .. }) => {
                let names = (1..).map(|i| self.path.with_extension(format!("damaged-{i}.json")));
                let aside = names.into_iter().find(|p| !p.exists()).expect("there are endless names");
                log::error!("scoreboard is damaged ({e}); keeping it as {}", aside.display());
                std::fs::rename(&self.path, &aside)
                    .map_err(|source| SongError::Io { path: self.path.clone(), source })?;
            }
            Err(e) => return Err(e),
        }
        self.unread = false;
        Ok(())
    }

    fn key(song: &str, difficulty: Difficulty, chart: u64) -> String {
        format!("{song}/{}/{chart:016x}", difficulty.file_stem())
    }

    pub fn board(&self, song: &str, difficulty: Difficulty, chart: u64) -> &[ScoreEntry] {
        self.boards.get(&Self::key(song, difficulty, chart)).map_or(&[], |v| v)
    }

    pub fn best(&self, song: &str, difficulty: Difficulty, chart: u64) -> Option<&ScoreEntry> {
        self.board(song, difficulty, chart).first()
    }

    fn replay_path(&self, name: &str) -> Option<PathBuf> {
        replays::is_name(name).then(|| self.path.with_file_name("replays").join(name))
    }

    /// `None` if the entry has no replay, or its file is missing or damaged.
    pub fn replay(&self, entry: &ScoreEntry) -> Option<Replay> {
        let path = self.replay_path(entry.replay.as_ref()?)?;
        replays::load(&path).inspect_err(|e| log::warn!("replay could not be read: {e}")).ok()
    }

    /// Also saves. Ties rank below the earlier score. Scores that drop off the board take their replays with them.
    pub fn add(
        &mut self,
        song: &str,
        difficulty: Difficulty,
        chart: u64,
        mut entry: ScoreEntry,
        replay: Option<&Replay>,
    ) -> Result<Placement, SongError> {
        if self.unread {
            // Writing now would replace scores that were never read.
            self.read()?;
        }
        let board = self.board(song, difficulty, chart);
        let previous_best = board.first().map(|e| e.score);
        let at = board.partition_point(|e| e.score >= entry.score);
        let rank = (at < KEEP && entry.score > 0).then_some(at);
        let mut replay_lost = false;
        if rank.is_some() {
            if let Some(replay) = replay {
                match replays::save(&self.path.with_file_name("replays"), chart, &entry, replay) {
                    Ok(name) => entry.replay = Some(name),
                    Err(e) => {
                        log::error!("replay could not be saved: {e}");
                        replay_lost = true;
                    }
                }
            }
            let board = self.boards.entry(Self::key(song, difficulty, chart)).or_default();
            board.insert(at, entry);
            let dropped = board.split_off(board.len().min(KEEP));
            write_json(&self.path, &self.boards)?;
            // Only once no saved score needs them.
            for path in dropped.iter().filter_map(|e| self.replay_path(e.replay.as_ref()?)) {
                if let Err(e) = std::fs::remove_file(&path) {
                    log::warn!("{}: {e}", path.display());
                }
            }
        }
        Ok(Placement { rank, previous_best, replay_lost })
    }
}
