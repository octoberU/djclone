//! Exports a finished song as a zip file. Only what the game plays: no source recordings and no project.

use anyhow::{Context, Result};
use djc_audio::flac;
use djc_song::{Packer, Song, SongFile, Source};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

/// An export running in the background.
pub struct Export(Receiver<Result<PathBuf>>);

impl Export {
    /// Packs a song folder into `to`, named after the folder.
    pub fn start(song: PathBuf, to: PathBuf) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || _ = tx.send(export(&song, &to)));
        Self(rx)
    }

    /// Returns the path of the zip file once, when it is done.
    pub fn poll(&self) -> Option<Result<PathBuf>> {
        match self.0.try_recv() {
            Ok(done) => Some(done),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(anyhow::anyhow!("Packing stopped unexpectedly"))),
        }
    }

    pub fn wait(&self) -> Result<PathBuf> {
        self.0.recv().context("Packing stopped unexpectedly")?
    }
}

pub fn export(song: &Path, to: &Path) -> Result<PathBuf> {
    let song = Song::open(song)?;
    for &d in song.file.charts.keys() {
        song.compiled(d)?;
    }
    let mut file = song.file.clone();
    let names: Vec<&str> = file.audio.list().into_iter().flatten().collect();
    // Each file once, even if lanes share it. One thread per file.
    let mut sounds: HashMap<String, Result<(String, Vec<u8>)>> = std::thread::scope(|s| {
        let jobs: Vec<_> = names
            .iter()
            .map(|&n| (n.to_owned(), song.source(n)))
            .collect::<HashMap<_, _>>()
            .into_iter()
            .map(|(n, source)| {
                let free = !names.iter().any(|o| o.eq_ignore_ascii_case(&in_flac(&n)));
                (n.clone(), s.spawn(move || sound(&n, &source, free)))
            })
            .collect();
        jobs.into_iter()
            .map(|(n, job)| (n, job.join().unwrap_or_else(|_| Err(anyhow::anyhow!("Packing stopped unexpectedly")))))
            .collect()
    });
    rename(&mut file, &sounds);
    file.validate().map_err(anyhow::Error::msg)?;

    let path = to.join(format!("{}.zip", song.id));
    // Inside a folder, so that unpacking by hand does not scatter files.
    let inside = |name: &str| format!("{}/{}", song.id, name.replace('\\', "/"));
    let mut write = || -> Result<()> {
        let mut zip = Packer::create(&path)?;
        zip.add(&inside("song.json"), &serde_json::to_vec_pretty(&file)?, true)?;
        for chart in file.charts.values() {
            zip.add(&inside(&chart.file), &song.source(&chart.file).read()?, true)?;
        }
        let mut order: Vec<_> = sounds.drain().collect();
        order.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, made) in order {
            let (name, bytes) = made?;
            zip.add(&inside(&name), &bytes, false)?;
        }
        Ok(zip.finish()?)
    };
    write().with_context(|| format!("could not write {}", path.display()))?;
    Ok(path)
}

fn rename(file: &mut SongFile, sounds: &HashMap<String, Result<(String, Vec<u8>)>>) {
    let a = &mut file.audio;
    for name in [&mut a.green, &mut a.red, &mut a.blue, &mut a.backing].into_iter().flatten() {
        if let Some(Ok((new, _))) = sounds.get(name) {
            *name = new.clone();
        }
    }
}

fn in_flac(name: &str) -> String {
    Path::new(name).with_extension("flac").to_string_lossy().into_owned()
}

/// Name and content of a sound in the package. WAV becomes FLAC (lossless), unless the new name is not `free`.
fn sound(name: &str, source: &Source, free: bool) -> Result<(String, Vec<u8>)> {
    let bytes = source.read().with_context(|| format!("could not read {}", source.path().display()))?;
    let wav = free && Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if let Some(flac) = wav.then(|| shrink(&bytes)).flatten() {
        return Ok((in_flac(name), flac));
    }
    Ok((name.into(), bytes))
}

/// `None` for WAV formats that the FLAC encoder does not take.
fn shrink(wav: &[u8]) -> Option<Vec<u8>> {
    let mut r = hound::WavReader::new(wav).ok()?;
    let spec = r.spec();
    let depth = spec.bits_per_sample as u32;
    if spec.sample_format != hound::SampleFormat::Int
        || !matches!(depth, 16 | 24)
        || !matches!(spec.channels, 1 | 2)
        || spec.sample_rate >= 1 << 20
    {
        return None;
    }
    let samples: Vec<i32> = r.samples::<i32>().collect::<Result<_, _>>().ok()?;
    let frames: Vec<[i32; 2]> = if spec.channels == 1 {
        samples.iter().map(|&v| [v; 2]).collect()
    } else {
        samples.as_chunks::<2>().0.to_vec()
    };
    (!frames.is_empty()).then(|| flac::encode(spec.sample_rate, depth, &frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_audio::Clip;
    use djc_core::chart::Note;
    use djc_core::{Chart, Difficulty, Lane, NoteKind, TempoMap};
    use djc_song::{ChartRef, Library, SONG_VERSION, Stems, Track, write_json};

    fn wav(seconds: u32, pitch: f32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(vec![]);
        let mut w = hound::WavWriter::new(
            &mut out,
            hound::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..48_000 * seconds {
            let v = ((i as f32 * pitch).sin() * 9000.0) as i16;
            w.write_sample(v).unwrap();
            w.write_sample(v / 2).unwrap();
        }
        w.finalize().unwrap();
        out.into_inner()
    }

    #[test]
    fn a_shared_song_is_the_same_song() {
        let root = std::env::temp_dir().join(format!("djc-export-{}", std::process::id()));
        let dir = root.join("songs/Night & Day");
        let chart =
            Chart { notes: vec![Note { tick: 480, lane: Lane::Red, kind: NoteKind::Tap }], ..Default::default() };
        let song = SongFile {
            version: SONG_VERSION,
            title: "夜 & Day".into(),
            tracks: vec![Track { title: "One".into(), ..Default::default() }],
            charter: String::new(),
            genre: String::new(),
            tempo: TempoMap::constant(120.0, 0.0),
            audio: Stems {
                green: Some("green.wav".into()),
                red: Some("red.wav".into()),
                blue: Some("green.wav".into()),
                backing: None,
            },
            gain: 0.8,
            preview: 0.5,
            length: 2.0,
            charts: [(Difficulty::Hard, ChartRef { file: "hard.json".into(), level: 3 })].into(),
        };
        write_json(&dir.join("song.json"), &song).unwrap();
        write_json(&dir.join("hard.json"), &chart).unwrap();
        // Must not be exported.
        for private in ["project.json", "sources/a.mp3", "backups/project-1.json"] {
            std::fs::create_dir_all(dir.join(private).parent().unwrap()).unwrap();
            std::fs::write(dir.join(private), "private").unwrap();
        }
        std::fs::write(dir.join("green.wav"), wav(2, 0.03)).unwrap();
        std::fs::write(dir.join("red.wav"), wav(2, 0.05)).unwrap();

        let zip = Export::start(dir.clone(), root.join("exports")).wait().unwrap();
        assert_eq!(zip, root.join("exports/Night & Day.zip"));
        // Exporting again gives an identical file.
        let first = std::fs::read(&zip).unwrap();
        export(&dir, &root.join("exports")).unwrap();
        assert!(std::fs::read(&zip).unwrap() == first);

        // As a player would use it: in a subfolder, still zipped.
        let theirs = root.join("theirs");
        std::fs::create_dir_all(theirs.join("From friends")).unwrap();
        std::fs::copy(&zip, theirs.join("From friends/downloaded (1).ZIP")).unwrap();
        let lib = Library::scan(&theirs);
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
        let [s] = &lib.songs[..] else { panic!("{} songs", lib.songs.len()) };
        assert_eq!((s.id.as_str(), s.file.title()), ("Night & Day", "夜 & Day".into()));
        assert_eq!(s.chart(Difficulty::Hard).unwrap(), chart);
        // Same fingerprint, so both share a scoreboard.
        assert_eq!(
            s.compiled(Difficulty::Hard).unwrap().1,
            Song::open(&dir).unwrap().compiled(Difficulty::Hard).unwrap().1
        );
        let stems = s.stems();
        assert!(stems[3].is_none());
        for (stem, wav) in [(0, "green.wav"), (1, "red.wav"), (2, "green.wav")] {
            let stem = stems[stem].as_ref().unwrap();
            assert_eq!(
                Clip::decode(stem.read().unwrap(), "flac").unwrap().frames,
                Clip::load(&dir.join(wav)).unwrap().frames
            );
        }
        let archive = djc_song::Archive::open(&zip).unwrap();
        let mut names: Vec<_> = archive.names().collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["Night & Day/green.flac", "Night & Day/hard.json", "Night & Day/red.flac", "Night & Day/song.json"]
        );

        // A folder wins over the zip file, and identical copies are listed once.
        std::fs::copy(&zip, root.join("songs/a.zip")).unwrap();
        std::fs::copy(&zip, theirs.join("b.zip")).unwrap();
        for (dir, zipped) in [(root.join("songs"), false), (theirs.clone(), true)] {
            let lib = Library::scan(&dir);
            assert_eq!((lib.songs.len(), lib.songs[0].zip().is_some()), (1, zipped));
        }
        let edit = root.join("edit");
        lib.songs[0].unpack(&edit).unwrap();
        assert_eq!(Song::open(&edit).unwrap().file, lib.songs[0].file);
        assert!(lib.songs[0].unpack(&edit).is_err() && edit.join("green.flac").exists(), "never over something else");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
