use djc_core::chart::Note;
use djc_core::*;
use djc_song::*;
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("djc-song-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

fn song_file() -> SongFile {
    SongFile {
        version: SONG_VERSION,
        title: String::new(),
        tracks: vec![
            Track { title: "One".into(), artist: "A".into(), ..Default::default() },
            Track { title: "Two".into(), artist: "B".into(), ..Default::default() },
        ],
        charter: String::new(),
        genre: String::new(),
        tempo: TempoMap::constant(120.0, 0.0),
        audio: Stems { green: Some("audio/green.flac".into()), ..Default::default() },
        gain: 1.0,
        preview: 0.0,
        length: 10.0,
        charts: [(Difficulty::Easy, ChartRef { file: "easy.json".into(), level: 1 })].into(),
    }
}
fn chart() -> Chart {
    Chart {
        notes: vec![
            Note { tick: 480, lane: Lane::Red, kind: NoteKind::Tap },
            Note { tick: 960, lane: Lane::Blue, kind: NoteKind::Scratch { len: 480, step: 240, dir: ScratchDir::Up } },
        ],
        ..Default::default()
    }
}

#[test]
fn library_loads_good_songs_and_reports_bad_ones() {
    let t = Temp::new("library");
    write_json(&t.0.join("good/song.json"), &song_file()).unwrap();
    write_json(&t.0.join("good/easy.json"), &chart()).unwrap();
    std::fs::create_dir_all(t.0.join("broken")).unwrap();
    std::fs::write(t.0.join("broken/song.json"), "{ nope").unwrap();
    std::fs::create_dir_all(t.0.join("not-a-song")).unwrap();
    let lib = Library::scan(&t.0);
    assert_eq!((lib.songs.len(), lib.errors.len()), (1, 1));
    let s = &lib.songs[0];
    assert_eq!((s.id.as_str(), s.file.title(), s.file.artist()), ("good", "One vs Two".into(), "A / B".into()));
    assert_eq!(s.chart(Difficulty::Easy).unwrap(), chart());
    assert_eq!(s.compiled(Difficulty::Easy).unwrap().0.notes.len(), 2);
    assert!(s.chart(Difficulty::Expert).is_err());
    assert!(lib.errors[0].to_string().contains("broken"));
}

#[test]
fn packages_cannot_reach_outside_their_folder() {
    let t = Temp::new("escape");
    for bad in ["../secret.flac", "C:/Windows/x.wav", "/etc/passwd", "", "..\\secret.flac", "\\\\server\\x"] {
        let mut f = song_file();
        f.audio.green = Some(bad.into());
        write_json(&t.0.join("s/song.json"), &f).unwrap();
        assert!(Song::open(&t.0.join("s")).is_err(), "{bad}");
    }
}

#[test]
fn scores_rank_persist_and_survive_damage() {
    let t = Temp::new("scores");
    let path = t.0.join("scores.json");
    let entry = |score| ScoreEntry {
        player: "DJ".into(),
        score,
        stars: 3,
        percent: 90.0,
        best_streak: 10,
        full_combo: false,
        when: 0,
        replay: None,
        power: None,
    };
    let mut book = ScoreBook::open(&path);
    assert!(book.add("s", Difficulty::Hard, 7, entry(100), None).unwrap().is_record(100));
    let tie = book.add("s", Difficulty::Hard, 7, entry(100), None).unwrap();
    assert_eq!((tie.rank, tie.is_record(100)), (Some(1), false));
    assert_eq!(book.add("s", Difficulty::Hard, 7, entry(0), None).unwrap().rank, None);
    for i in 0..12 {
        book.add("s", Difficulty::Hard, 7, entry(200 + i), None).unwrap();
    }
    assert_eq!(book.add("s", Difficulty::Hard, 7, entry(50), None).unwrap().rank, None);
    let book = ScoreBook::open(&path);
    assert_eq!(book.board("s", Difficulty::Hard, 7).len(), 10);
    assert_eq!(book.best("s", Difficulty::Hard, 7).unwrap().score, 211);
    assert!(book.best("s", Difficulty::Hard, 8).is_none());
    std::fs::write(&path, "garbage").unwrap();
    assert!(ScoreBook::open(&path).best("s", Difficulty::Hard, 7).is_none());
    assert_eq!(std::fs::read_to_string(t.0.join("scores.damaged-1.json")).unwrap(), "garbage");
}

#[test]
fn a_zip_with_a_huge_song_file_is_refused() {
    let t = Temp::new("huge");
    let mut zip = djc_song::Packer::create(&t.0.join("bomb.zip")).unwrap();
    zip.add("x/song.json", &vec![b' '; 40 << 20], true).unwrap();
    zip.finish().unwrap();
    let lib = Library::scan(&t.0);
    assert!(lib.songs.is_empty());
    assert!(lib.errors[0].to_string().contains("too large"), "{}", lib.errors[0]);
}

/// A run on a chart with taps in every beat. Presses come `late` seconds late.
fn recorded(late: f64) -> (djc_core::Stats, djc_core::Replay) {
    use djc_core::{Action, Chart, Input, Lane, Note, NoteKind, PPQ, Recorder, Rules, Session, TempoMap};
    let notes = (1..300).map(|b| Note { tick: b * PPQ, lane: Lane::Red, kind: NoteKind::Tap }).collect();
    let chart = Chart { notes, ..Default::default() }.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
    let mut s = Session::new(chart.into(), Rules::default());
    let mut r = Recorder::default();
    for b in 1..300 {
        let time = b as f64 * 0.5 + late;
        r.input(&mut s, Input { time, action: Action::Down(Lane::Red) });
        r.input(&mut s, Input { time: time + 0.07, action: Action::Up(Lane::Red) });
    }
    r.advance(&mut s, 200.0);
    (s.stats(), r.finish())
}

#[test]
fn replays_are_kept_with_their_scores() {
    let t = Temp::new("replays");
    let path = t.0.join("scores.json");
    let files = || std::fs::read_dir(t.0.join("replays")).map_or(0, |d| d.count());
    let mut book = ScoreBook::open(&path);
    let (stats, replay) = recorded(0.01);
    let entry = |score| ScoreEntry { score, ..ScoreEntry::new("DJ", &stats) };
    // An older score without one.
    book.add("s", Difficulty::Hard, 7, entry(5000), None).unwrap();
    for i in 0..9 {
        assert!(!book.add("s", Difficulty::Hard, 7, entry(100 + i), Some(&replay)).unwrap().replay_lost);
    }
    assert_eq!(files(), 9);
    let mut book = ScoreBook::open(&path);
    let board = book.board("s", Difficulty::Hard, 7).to_vec();
    assert_eq!(book.replay(&board[0]), None);
    assert!(board[1..].iter().all(|e| book.replay(e).as_ref() == Some(&replay)));

    // Two equal runs in the same second push out the two lowest.
    let gone: Vec<_> = board[8..].iter().map(|e| t.0.join("replays").join(e.replay.as_ref().unwrap())).collect();
    for _ in 0..2 {
        book.add("s", Difficulty::Hard, 7, entry(900), Some(&replay)).unwrap();
    }
    assert_eq!(files(), 9);
    assert!(gone.iter().all(|f| !f.exists()));
    // One that does not make the board leaves nothing behind.
    assert_eq!(book.add("s", Difficulty::Hard, 7, entry(1), Some(&replay)).unwrap().rank, None);
    assert_eq!(files(), 9);

    let kept = book.board("s", Difficulty::Hard, 7)[1].clone();
    let file = t.0.join("replays").join(kept.replay.as_ref().unwrap());
    let size = std::fs::metadata(&file).unwrap().len();
    assert!(size < 1500, "{size} bytes for 299 notes");
    std::fs::write(&file, "garbage").unwrap();
    assert_eq!(book.replay(&kept), None);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(book.replay(&kept), None);
    // A name in an edited scoreboard cannot point elsewhere.
    for name in ["../scores.json", "../x.replay", "a/b.replay", ".replay", "C:x.replay"] {
        assert_eq!(book.replay(&ScoreEntry { replay: Some(name.into()), ..kept.clone() }), None);
    }

    // Without a folder to write to, the score still counts.
    let blocked = Temp::new("replays-blocked");
    std::fs::write(blocked.0.join("replays"), "").unwrap();
    let mut book = ScoreBook::open(&blocked.0.join("scores.json"));
    let p = book.add("s", Difficulty::Hard, 7, entry(10), Some(&replay)).unwrap();
    assert_eq!((p.rank, p.replay_lost), (Some(0), true));
}
