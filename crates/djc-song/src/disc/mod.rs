//! Read-only PS3 mixes. Read the catalogue during discovery, charts on selection and audio on playback.
mod battle;
mod campaign;
mod chart;
mod decks;
mod image;

pub use battle::Recording;
pub use campaign::{Campaign, Club, Set, SetKind};
pub use decks::PowerDeck;

use crate::{ChartRef, Library, SONG_VERSION, Song, SongError, SongFile, Source, Stems, Track};
use anyhow::{Context, Result, ensure};
use djc_core::{Chart, Difficulty, Lane, NoteKind, TempoMap, Tick};
use image::Image;
use roxmltree::Node;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Says who plays what in a battle mix.
const CHUNKS: &str = "CHUNKREMIX.XML";

#[derive(Debug)]
pub(crate) struct Mix {
    pub files: HashMap<String, Source>,
    samples: HashMap<u32, Lane>,
    sequel: bool,
    /// Only leads from one mix of a megamix to the next.
    bridge: bool,
}

/// Where to put a clip from the disc's separate freestyle bank, in seconds.
#[derive(Clone, Copy, Debug)]
pub struct SampleCue {
    pub index: u32,
    pub lane: usize,
    pub start: f64,
    pub end: f64,
}

impl Mix {
    pub fn chart(&self, name: &str) -> Result<(Chart, HashMap<(Tick, usize), u32>)> {
        let bytes = self.files.get(name).context("missing disc chart")?.read()?;
        let mut d = chart::decode(&bytes, self.sequel, &self.samples)?;
        if let Some(chunks) = self.files.get(CHUNKS).filter(|_| !d.switches.is_empty()) {
            d.chart.turns = battle::turns(&String::from_utf8_lossy(&chunks.read()?), &d.switches)?;
        }
        Ok((d.chart, d.cues))
    }
}

impl Song {
    pub fn disc_game(&self) -> Option<&'static str> {
        self.disc().map(|mix| if mix.sequel { "DJ Hero 2" } else { "DJ Hero" })
    }

    /// Seconds of silence that the encoder of the disc has put before the music. The charts do not know about it, so it
    /// has to be left out. Found by comparing the beginnings of the sounds with the notes, on all mixes alike, and with
    /// the crossfades that are heard in recordings of the original.
    pub fn disc_padding(&self) -> f64 {
        self.disc().map_or(0.0, |mix| if mix.sequel { 0.025 } else { 0.033 })
    }

    /// A short piece between two mixes of a megamix, which is not for playing by itself.
    pub fn is_bridge(&self) -> bool {
        self.disc().is_some_and(|mix| mix.bridge)
    }

    pub fn disc_samples(&self, difficulty: Difficulty) -> Result<Option<(Source, Vec<SampleCue>)>> {
        let Some(mix) = self.disc() else {
            return Ok(None);
        };
        let Some(bank) = mix.files.get("FSS.FSB") else {
            return Ok(None);
        };
        let name = &self.file.charts.get(&difficulty).context("missing difficulty")?.file;
        let (chart, cues) = mix.chart(name)?;
        let mut zones = Vec::new();
        for n in chart.notes {
            if matches!(n.kind, NoteKind::FreeScratch { .. } | NoteKind::Freestyle { .. })
                && let Some(&index) = cues.get(&(n.tick, n.lane.index()))
            {
                zones.push(SampleCue {
                    index,
                    lane: n.lane.index(),
                    start: self.file.tempo.seconds(n.tick),
                    end: self.file.tempo.seconds(n.tick + n.kind.len()),
                });
            }
        }
        Ok(Some((bank.clone(), zones)))
    }
}

impl Library {
    /// Editor projects and ordinary songs still use scan() without looking outside their folder.
    pub fn for_game(songs: &Path) -> Self {
        let mut library = if matches!(songs.try_exists(), Ok(false)) { Self::default() } else { Self::scan(songs) };
        // Builds from source have their discs elsewhere.
        let dir = std::env::var_os("DJC_DISCS").map(PathBuf::from).or_else(|| {
            let exe = std::env::current_exe().ok()?;
            exe.parent().map(Path::to_path_buf)
        });
        if let Some(dir) = dir
            && let Err(e) = library.discs(&dir)
        {
            log::warn!("looking for discs: {e}");
        }
        library
    }

    /// Adds the mixes and campaigns of all disc images in a folder.
    pub fn discs(&mut self, dir: &Path) -> std::io::Result<()> {
        let mut paths: Vec<_> = std::fs::read_dir(dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso")) && p.is_file())
            .collect();
        if paths.is_empty() {
            return Ok(());
        }
        paths.sort();
        let mut found: Vec<Campaign> = vec![];
        let mut known: HashSet<_> = self.songs.iter().map(|s| s.id.to_lowercase()).collect();
        for path in paths {
            let before = self.songs.len();
            let result = catalogue(&path, |song| match song {
                Ok(s) if known.insert(s.id.to_lowercase()) => self.songs.push(s),
                Ok(_) => {}
                Err(e) => {
                    log::warn!("{}: {e:#}", path.display());
                    self.errors.push(SongError::invalid(&path, format!("{e:#}")));
                }
            });
            match result {
                Ok(mut image) => {
                    log::info!("{}: {} new mixes", path.display(), self.songs.len() - before);
                    match campaign::read(&mut image, &self.songs) {
                        Ok(c) if found.iter().all(|f| f.game != c.game) => found.push(c),
                        Ok(_) => {}
                        Err(e) => log::warn!("no campaign on {}: {e:#}", path.display()),
                    }
                }
                Err(e) => log::warn!("ignoring {}: {e:#}", path.display()),
            }
        }
        found.sort_by_key(|c| c.game);
        self.campaigns = found;
        self.songs.sort_by_key(|s| (s.disc_game(), s.file.title().to_lowercase(), s.id.clone()));
        Ok(())
    }
}

fn catalogue(path: &Path, mut add: impl FnMut(Result<Song>)) -> Result<Image> {
    let mut image = Image::open(path)?;
    let xml = image.text("AUDIO/AUDIOTRACKS/TRACKLISTING.XML")?;
    let document = roxmltree::Document::parse(&xml)?;
    let ids = image.text("TEXT/TRAC/TRACID.TXT").unwrap_or_default();
    let names = ["E", "US", "F", "FCAN"]
        .into_iter()
        .find_map(|lang| image.text(&format!("TEXT/TRAC/TRAC{lang}.TXT")).ok())
        .unwrap_or_default();
    let strings = ids.lines().map(|s| s.trim().to_ascii_uppercase()).zip(names.split('\0')).collect();
    for track in document.root_element().children().filter(|n| n.has_tag_name("Track")) {
        let folder = field(track, "FolderLocation").replace('\\', "/").to_ascii_uppercase();
        let Some(id) = folder.strip_prefix("AUDIO/AUDIOTRACKS/DJH") else { continue };
        if id.is_empty()
            || !id.bytes().all(|b| b.is_ascii_digit())
            || field(track, "IsTutorialTrack") == "1"
            || field(track, "DebugOnly") == "1"
            || field(track, "MixName").starts_with("STR_TRACK_CALIBRATION")
            || track.attribute("ingame") == Some("false")
            || track.attribute("ondisc") == Some("false")
        {
            continue;
        }
        add(song(&mut image, path, &folder, id, track, &strings).with_context(|| format!("DJH{id}")));
    }
    Ok(image)
}

fn field<'a>(track: Node<'a, '_>, tag: &str) -> &'a str {
    track.children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text()).unwrap_or_default().trim()
}

fn song(
    image: &mut Image,
    path: &Path,
    folder: &str,
    number: &str,
    track: Node<'_, '_>,
    strings: &HashMap<String, &str>,
) -> Result<Song> {
    let sequel = image.sequel();
    let game = if sequel { 2 } else { 1 };
    let id = format!("djh{game}-{number}");
    let labels = |tag: &str| {
        track
            .children()
            .filter(|n| n.has_tag_name(tag))
            .filter_map(|n| n.text())
            .map(|s| strings.get(&s.trim().to_ascii_uppercase()).copied().unwrap_or(s).trim().to_owned())
            .collect::<Vec<_>>()
    };
    let mut artists = labels("MixArtist");
    let titles = labels("MixName");
    if titles.len() == 1 && artists.len() > 1 {
        artists = vec![artists.join(" / ")];
    }
    let tracks = titles
        .into_iter()
        .enumerate()
        .map(|(i, title)| Track {
            title,
            artist: artists.get(i).or(artists.first()).cloned().unwrap_or_default(),
            ..Track::default()
        })
        .collect();

    let mut samples = HashMap::new();
    for sample in track.children().filter(|n| n.has_tag_name("FSSampleStreamAss")) {
        if let Some(index) = sample.attribute("Sample").and_then(|s| s.parse().ok()) {
            let lane = match sample.text() {
                Some("0") => Lane::Green,
                Some("1") => Lane::Blue,
                _ => Lane::Red,
            };
            samples.insert(index, lane);
        }
    }
    let recordings: Vec<_> = image.list(folder).into_iter().filter(|n| n.ends_with(".AIS")).collect();
    let mut files = HashMap::new();
    let mut include = |name: String, is_chart: bool| {
        let range = image.get(&format!("{folder}/{name}"))?;
        if range.size == 0 || range.size > if is_chart { 512 << 10 } else { 96 << 20 } {
            return None;
        }
        files.insert(
            name.clone(),
            Source::Disc { iso: path.into(), name: format!("{folder}/{name}"), offset: range.offset, size: range.size },
        );
        Some(name)
    };
    let guitar = field(track, "IsAGuitarTrack") == "1";
    let bridge = field(track, "IsMegamixBridge") == "1";
    let bank = if sequel {
        "DJ.FSB"
    } else if guitar {
        "TWOPLAYER/MEDIUM/AUDIOTRACK_MAIN_P2.FSB"
    } else {
        "SINGLEPLAYER/MEDIUM/AUDIOTRACK_MAIN.FSB"
    };
    let bank = include(bank.into(), false).context("missing DJ audio")?;
    let backing = if guitar { include("TWOPLAYER/GUITAR/AUDIOTRACK_MAIN_P1.FSB".into(), false) } else { None };
    let audio = Stems { green: Some(bank.clone()), red: Some(bank.clone()), blue: Some(bank), backing };
    if sequel {
        include("FSS.FSB".into(), false);
        // One mix has a leftover list, although it was not made for two.
        if track.descendants().any(|n| n.has_tag_name("LeaderboardID") && n.attribute("custombattle").is_some()) {
            include(CHUNKS.into(), true);
        }
        recordings.into_iter().for_each(|name| _ = include(name, true));
    }
    let mut charts = BTreeMap::new();
    let complexity = if sequel {
        field(track, "TrackComplexity").parse::<u8>().unwrap_or(0) / 25
    } else {
        field(track, "Complexity").parse::<u8>().unwrap_or(0)
    };
    for d in Difficulty::ALL {
        let index = d as u8 + 1;
        let name = if sequel {
            format!("DJ_{}.XMK", d.name().to_ascii_uppercase())
        } else if guitar {
            format!("TWOPLAYER/MEDIUM/MARKUP_MAIN_P2_{index}.FSGMUB")
        } else {
            format!("SINGLEPLAYER/MEDIUM/MARKUP_MAIN_P1_{index}.FSGMUB")
        };
        if let Some(file) = include(name, true) {
            charts.insert(d, ChartRef { file, level: (index * 2 - 1 + complexity.min(4)).min(10) });
        }
    }
    ensure!(!charts.is_empty(), "missing DJ charts");
    let bpm = field(track, "BPM").parse::<f64>()?;
    let length = field(track, "TrackDuration").parse().unwrap_or_default();
    let preview = field(track, "PreviewLoopPointStartInBars").parse::<f64>().unwrap_or_default() * 240.0 / bpm;
    let file = SongFile {
        version: SONG_VERSION,
        title: String::new(),
        tracks,
        charter: if sequel { "DJ Hero 2" } else { "DJ Hero" }.into(),
        genre: field(track, "AnimationGenre").into(),
        tempo: TempoMap::constant(bpm, 0.0),
        audio,
        gain: 1.0,
        preview: if (0.0..length).contains(&preview) { preview } else { 0.0 },
        length,
        charts,
    };
    file.validate().map_err(anyhow::Error::msg)?;
    Ok(Song::from_disc(id, path.join(folder), file, Mix { files, samples, sequel, bridge }))
}

#[cfg(test)]
mod tests;
