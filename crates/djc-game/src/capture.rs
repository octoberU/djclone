//! Renders stills and films of screens without a window, to check layouts and to compare with reference footage.
//! The same names always give the same stills.

use crate::app::{App, Cx, Go, Nav, Screen};
use crate::screens::editor::{Editor, Tab};
use crate::screens::*;
use crate::street::{DIVE, Spot};
use anyhow::Context;
use djc_core::{
    Chart, Difficulty, Effect, EffectZone, FaderChange, FaderPos, Lane, Note, NoteKind, PPQ, ScratchDir, Span, Stats,
    TempoMap,
};
use djc_edit::Document;
use djc_gfx::Renderer;
use djc_input::{Button, Event, Kind, Source};
use djc_song::{ChartRef, SONG_VERSION, Song, SongFile, Stems, Track, write_json};
use djc_ui::anim::Ease;
use djc_ui::{Canvas, Color, Key, Mods, MouseButton, Paint, Press, Print, Rect, ShapeKind, Stage, rgb, vec2, vec3};
use std::io::Write;
use std::path::Path;

const SIZE: (u32, u32) = (1920, 1200);
/// For names ending in `-wide`.
const WIDE: (u32, u32) = (2560, 1080);

/// A chart with every kind of note, spaced so each appears alone at some point.
fn sampler() -> Chart {
    use Lane::*;
    let at = |b: f64| (b * PPQ as f64) as i32;
    let n = |beat: f64, lane, kind| Note { tick: at(beat), lane, kind };
    let scratch = |len, step, dir| NoteKind::Scratch { len: at(len), step: at(step), dir };
    let mut notes: Vec<_> = (0..10).map(|i| n(i as f64, [Green, Red, Blue][i % 3], NoteKind::Tap)).collect();
    notes.extend([
        n(12.0, Green, NoteKind::FreeScratch { len: at(3.0) }),
        n(16.0, Red, NoteKind::Hold { len: at(3.0) }),
        n(17.0, Blue, NoteKind::Tap),
        n(20.0, Blue, scratch(2.0, 0.5, ScratchDir::Any)),
        n(21.0, Red, NoteKind::Tap),
        n(24.0, Green, NoteKind::Tap),
        n(25.0, Red, NoteKind::Tap),
        n(26.0, Blue, NoteKind::Tap),
        n(27.0, Red, NoteKind::Tap),
        n(29.0, Blue, NoteKind::Tap),
        n(31.0, Green, NoteKind::Tap),
        n(33.0, Green, scratch(1.0, 0.25, ScratchDir::Up)),
    ]);
    // Enough notes after the interesting part to fill the star meter at a normal pace.
    notes.extend(
        (36..260)
            .filter(|b| ![43, 46, 56, 59].contains(b) && !(50..56).contains(b))
            .filter(|b| !(88..96).contains(b) || b % 3 == 2)
            .map(|b| n(b as f64, [Green, Blue, Red][b % 3], NoteKind::Tap)),
    );
    notes.extend([
        n(51.0, Green, NoteKind::SlowScratch { len: at(2.0), dir: ScratchDir::Up }),
        n(54.0, Blue, NoteKind::SlowScratch { len: at(1.5), dir: ScratchDir::Down }),
        n(56.0, Red, NoteKind::Freestyle { len: at(4.0) }),
    ]);
    let f = |beat: f64, pos| FaderChange { tick: at(beat), pos };
    use FaderPos::{Center, Left, Right};
    let mut fader =
        vec![f(28.0, Right), f(30.0, Center), f(30.5, Left), f(34.0, Center), f(42.0, Left), f(48.0, Center)];
    // Suggestions where the crossfader is free.
    fader.extend([f(88.5, Left), f(90.0, Center), f(91.0, Right), f(92.0, Left), f(93.0, Center)]);
    let spikes = [37.0, 37.5].map(|b| f(b, Left)).into_iter();
    let spikes = spikes.chain([38.5, 38.75, 39.0, 39.25].map(|b| f(b, Right)));
    let spikes = spikes.chain([f(44.0, Center), f(44.5, Center), f(46.0, Right)]);
    let spikes = spikes.chain([94.0, 94.5, 95.0].map(|b| f(b, Right))).collect();
    let zone = |beat: f64, lane, effect| EffectZone { span: Span { tick: at(beat), len: at(8.0) }, lane, effect };
    let effects = vec![zone(64.0, None, Effect::BeatRoll), zone(76.0, Some(Blue), Effect::Delay)];
    let mut chart = Chart {
        notes,
        fader,
        spikes,
        free_fader: vec![Span { tick: at(88.0), len: at(8.0) }],
        euphoria: vec![Span { tick: 24 * PPQ, len: at(3.5) }],
        effects,
        ..Default::default()
    };
    chart.normalize();
    chart
}

/// A silent mono WAV file.
pub fn silence(seconds: u32) -> Vec<u8> {
    const RATE: u32 = 8000;
    let bytes = seconds * RATE * 2;
    let mut out = Vec::with_capacity(bytes as usize + 44);
    out.extend(b"RIFF");
    out.extend((bytes + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.resize(bytes as usize + 44, 0);
    out
}

/// Writes the sampler as a song folder.
pub fn sampler_song(dir: &Path) -> anyhow::Result<Song> {
    let dir = dir.join("sampler");
    std::fs::create_dir_all(&dir)?;
    write_json(&dir.join("hard.json"), &sampler())?;
    let track = |title: &str, artist: &str| Track { title: title.into(), artist: artist.into(), ..Default::default() };
    let mut audio = Stems::default();
    audio.set(None, "backing.wav".into());
    std::fs::write(dir.join("backing.wav"), silence(130))?;
    let song = SongFile {
        version: SONG_VERSION,
        title: String::new(),
        tracks: vec![track("Example Track", "First Artist"), track("Another One", "Second Artist")],
        charter: String::new(),
        genre: "Sampler".into(),
        tempo: TempoMap::constant(120.0, 0.0),
        audio,
        gain: 1.0,
        preview: 0.0,
        length: 130.0,
        charts: [(Difficulty::Hard, ChartRef { file: "hard.json".into(), level: 6 })].into(),
    };
    write_json(&dir.join("song.json"), &song)?;
    Ok(Song::open(&dir)?)
}

/// One picture to take.
struct Shot {
    name: String,
    screen: Box<dyn Screen>,
    /// Seconds of animation to run first.
    settle: f32,
}

fn deck_events() -> Vec<Event> {
    use Button::*;
    let press = |button| Kind::Button { button, down: true };
    let release = |button| Kind::Button { button, down: false };
    let kinds = [
        Kind::Connected(true),
        press(Start),
        release(Start),
        press(Up),
        release(Up),
        press(Left),
        release(Left),
        Kind::Effects(0.0),
        Kind::Effects(0.45),
        Kind::Fader { position: 0.0, delta: 0.0, zone: FaderPos::Center },
        Kind::Fader { position: 0.82, delta: 0.82, zone: FaderPos::Right },
        press(Euphoria),
        press(Green),
        press(Blue),
        Kind::Platter { raw: 6, dt: 0.0 },
        Kind::Platter { raw: 6, dt: 0.05 },
    ];
    kinds.into_iter().map(|kind| Event { time: 0.0, source: Source::Pad(0), kind }).collect()
}

fn shots(cx: &mut Cx, out: &Path, names: &[String]) -> anyhow::Result<Vec<Shot>> {
    let wanted = |name: &str| names.is_empty() || names.iter().any(|n| name.starts_with(n.as_str()));
    let mut list: Vec<Shot> = vec![];
    let mut add = |name: &str, settle, screen: Box<dyn Screen>| list.push(Shot { name: name.into(), screen, settle });
    // `flipped`: with the platter turned around.
    cx.settings.input.flipped |= names.iter().any(|n| n == "flipped");
    let song = sampler_song(out)?;
    if wanted("title") {
        add("title", 2.0, Box::<Title>::default());
    }
    for name in names.iter().filter(|n| n.starts_with("art-")) {
        add(name, 0.5, Box::new(Artwork(name[4..].into())));
    }
    if wanted("menu") {
        let mut s = MainMenu::new();
        s.nav(cx, Nav::Down);
        add("menu", 2.0, Box::new(s));
    }
    if wanted("menu-update") {
        let new = djc_jobs::update::Release::pretend([0, 2, 0]);
        let mut s = MainMenu::new();
        s.offer(new.clone());
        add("menu-update", 2.0, Box::new(s));
        let mut s = MainMenu::new();
        s.offer(new);
        (0..5).for_each(|_| _ = s.nav(cx, Nav::Down));
        add("menu-update-chosen", 2.0, Box::new(s));
    }
    if wanted("update") {
        let new = djc_jobs::update::Release::pretend([0, 2, 0]);
        add("update", 2.0, Box::new(UpdateScreen::posed(&new, None)));
        let why = "DJ Clone is open twice. Close the other window";
        add("update-failed", 2.0, Box::new(UpdateScreen::posed(&new, Some(why))));
    }
    if wanted("songs") {
        add("songs", 2.0, Box::new(SongSelect::new(cx)));
    }
    if wanted("edit-list") {
        add("edit-list", 2.0, Box::new(EditList::new(cx)));
        let mut s = EditList::new(cx);
        s.nav(cx, Nav::Down);
        s.nav(cx, Nav::Alt);
        add("edit-list-delete", 2.0, Box::new(s));
    }
    if wanted("edit-new") {
        add("edit-new-empty", 0.5, Box::new(NewSong::new(cx)));
        if let Some(file) = song.stems().into_iter().flatten().next() {
            add("edit-new-filled", 1.0, Box::new(NewSong::new(cx).with(0, &file.path())));
        }
    }
    // A real song shows more than the silent sampler.
    let work = cx.library.songs.iter().find(|s| s.dir.is_dir()).unwrap_or(&song).dir.clone();
    for (tab, name) in [
        (Tab::Compose, "edit-compose"),
        (Tab::Mix, "edit-mix"),
        (Tab::Metadata, "edit-metadata"),
        (Tab::View, "edit-view"),
    ] {
        if wanted(name) {
            let editor = Editor::new(cx, Document::open(&work)?);
            add(name, 1.0, Box::new(editor.at(cx, tab, 31.3)));
        }
    }
    // Panels that open over the mix. A song with two recordings shows most.
    let mixed = cx
        .library
        .songs
        .iter()
        .map(|s| s.dir.clone())
        .find(|d| Document::open(d).is_ok_and(|d| d.project().sources.len() > 1));
    let mixed = names.iter().find_map(|n| n.strip_prefix("mix=")).map(|d| cx.root.join("songs").join(d)).or(mixed);
    if let Some(dir) = mixed {
        for (name, guide, timing, curves) in [
            ("mix-first", true, None, false),
            ("mix-plain", false, None, false),
            ("mix-curves", false, None, true),
            ("mix-beats", false, Some(0), false),
            ("mix-over-wide", true, None, true),
        ] {
            if wanted(name) {
                let mut editor = Editor::new(cx, Document::open(&dir)?).at(cx, Tab::Mix, 31.3);
                editor.show_mix(cx, guide, timing, curves);
                add(name, 1.0, Box::new(editor));
            }
        }
        // Assisted mapping. `assist-3-2-45` is the third section with its second choice, at 45 %.
        for name in names.iter().filter(|n| n.starts_with("assist")) {
            let mut numbers = name.split('-').skip(1).map(|n| n.parse::<usize>().unwrap_or(0));
            let mut next = |or: usize| numbers.next().unwrap_or(or);
            let (spot, slot, part) = (next(1).max(1) - 1, next(1).checked_sub(1), next(20) as f64 / 100.0);
            let mut editor = Editor::new(cx, Document::open(&dir)?).at(cx, Tab::Compose, 0.0);
            editor.show_assist(cx, spot, slot, part);
            add(name, 0.5, Box::new(editor));
        }
        if wanted("mix-key") {
            let mut doc = Document::open(&dir)?;
            doc.edit("Match the vocals", |p| p.sources[0].vocals = djc_edit::Vocals::Match);
            let mut editor = Editor::new(cx, doc).at(cx, Tab::Mix, 31.3);
            editor.show_mix(cx, false, None, false);
            add("mix-key", 1.0, Box::new(editor));
        }
    }
    for pose in poses().into_iter().filter(|p| wanted(p.name)) {
        let editor = Editor::new(cx, Document::open(&song.dir)?).at(cx, Tab::Compose, pose.at);
        add(pose.name, 1.0, Box::new(Posed { editor, pose, struck: false }));
    }
    if wanted("settings") {
        let mut s = SettingsScreen::new();
        (0..4).for_each(|_| _ = s.nav(cx, Nav::Down));
        add("settings", 2.0, Box::new(s));
        let mut s = SettingsScreen::new();
        (0..2).for_each(|_| _ = s.nav(cx, Nav::Alt));
        (0..4).for_each(|_| _ = s.nav(cx, Nav::Down));
        add("settings-lower", 2.0, Box::new(s));
    }
    if wanted("calibrate") {
        add("calibrate", 0.5, Box::new(Calibrate::new()));
        let taps = [31.0, 44.0, 38.0, 52.0, 29.0, 41.0, 47.0, 35.0, 40.0, 33.0];
        add("calibrate-screen", 1.0, Box::new(Calibrate::posed(&cx.settings, 6.35, &taps[..3])));
        add("calibrate-done", 1.0, Box::new(Calibrate::posed(&cx.settings, 6.0, &taps)));
    }
    if wanted("scores") {
        add("scores", 2.0, Box::new(Scores::new(song.clone(), Difficulty::Hard, 0)));
    }
    if wanted("scores-replay") {
        best_run(cx, &song)?;
        add("scores-replay", 2.0, Box::new(Scores::new(song.clone(), Difficulty::Hard, 7)));
    }
    if wanted("replay") {
        let (entry, replay) = recording(&song)?;
        let mut p = Play::watch(cx, &song, Difficulty::Hard, &entry, replay)?;
        p.skip_to(cx, 8.35);
        add("replay", 0.0, Box::new(Still(p)));
    }
    if wanted("credits") {
        add("credits", 0.5, Box::new(Credits::new()));
    }
    if wanted("deck") {
        let mut s = DeckTest::new(cx.settings.input.flipped);
        deck_events().iter().for_each(|e| s.feed(e));
        add("deck", 0.7, Box::new(s));
    }
    if wanted("results") {
        let stats = Stats {
            score: 184_350,
            notes_hit: 231,
            notes_total: 240,
            fades_hit: 18,
            fades_total: 20,
            perfects: 143,
            best_streak: 97,
            stars: 4,
            mean_error: 0.0042,
        };
        add("results", 9.0, Box::new(Results::new(song.clone(), Difficulty::Hard, 0, stats, Mode::Demo)));
        // Moments of the animation, such as `results-3.40`.
        for name in names.iter().filter(|n| n.starts_with("results-") && *n != "results-best") {
            add(name, name[8..].parse()?, Box::new(Results::new(song.clone(), Difficulty::Hard, 0, stats, Mode::Demo)));
        }
    }
    if wanted("results-best") {
        let results = best_run(cx, &song)?;
        add("results-best", 9.0, Box::new(results));
    }
    if wanted("loading") {
        add("loading", 1.0, Box::new(Play::new(cx, &song, Difficulty::Hard, Mode::Demo)?));
    }
    // Inspect an exact frame from a library chart, for example mix-djh1-331-expert-20.35.
    for name in names.iter().filter(|n| n.starts_with("mix-")) {
        let (id, difficulty, at) = mix_spec(&name[4..])?;
        let mix = cx.library.songs.iter().find(|s| s.id == id).context("unknown mix")?.clone();
        let mut p = Play::new(cx, &mix, difficulty, Mode::Demo)?;
        p.skip_to(cx, at);
        add(name, 0.0, Box::new(Still(p)));
    }
    // Any other moment can be asked for by name, such as `play-08.35`.
    let asked = names.iter().filter_map(|n| n.strip_prefix("play-")?.parse().ok());
    let mut times: Vec<f64> =
        [1.9, 4.2, 6.6, 7.6, 10.4, 12.1, 13.1, 14.03, 15.4, 17.0, 30.0].into_iter().chain(asked).collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    for t in times {
        let name = format!("play-{t:05.2}");
        if wanted(&name) {
            let mut p = Play::new(cx, &song, Difficulty::Hard, Mode::Demo)?;
            p.skip_to(cx, t);
            add(&name, 0.0, Box::new(Still(p)));
        }
    }
    // The same moments with every input wrong from 13.5 s on.
    for name in names.iter().filter(|n| n.starts_with("slip-")) {
        let mut p = Play::new(cx, &song, Difficulty::Hard, Mode::Demo)?;
        p.slip(13.5, f64::MAX);
        p.skip_to(cx, name[5..].parse()?);
        add(name, 0.0, Box::new(Still(p)));
    }
    // The same moments in euphoria, which starts at 14 s, or in the middle of a rewind.
    for name in names.iter().filter(|n| n.starts_with("burn-") || n.starts_with("back-")) {
        let mut p = Play::new(cx, &song, Difficulty::Hard, Mode::Demo)?;
        if name.starts_with("burn-") {
            p.press(14.0, djc_core::Action::Euphoria);
        }
        p.skip_to(cx, name[5..].parse()?);
        if name.starts_with("back-") {
            p.show_rewind();
        }
        add(name, 0.0, Box::new(Still(p)));
    }
    if wanted("pause") {
        let mut p = Play::new(cx, &song, Difficulty::Hard, Mode::Demo)?;
        p.skip_to(cx, 10.4);
        p.show_pause();
        add("pause", 0.5, Box::new(p));
    }
    Ok(list)
}

/// The editor with a key pressed and the mouse somewhere, over the sampler song.
struct Pose {
    name: &'static str,
    /// Seconds into the song.
    at: f64,
    key: char,
    /// The button goes down at the first of two places and is still down at the second.
    mouse: Vec<(f32, f32)>,
}

fn poses() -> Vec<Pose> {
    let pose = |name, at, key, mouse: &[(f32, f32)]| Pose { name, at, key, mouse: mouse.to_vec() };
    vec![
        pose("edit-tool-select", 8.0, '1', &[(700.0, 945.0), (1330.0, 1040.0)]),
        pose("edit-tool-move", 8.0, '1', &[(790.0, 1023.0), (860.0, 955.0)]),
        pose("edit-tool-tap", 8.0, '2', &[(770.0, 620.0)]),
        pose("edit-tool-fill", 3.0, '2', &[(1330.0, 955.0), (1530.0, 955.0)]),
        pose("edit-tool-hold", 8.0, '3', &[(810.0, 700.0), (890.0, 420.0)]),
        pose("edit-tool-scratch", 5.4, '4', &[(1130.0, 1023.0), (1330.0, 1023.0)]),
        pose("edit-tool-red", 5.4, '4', &[(960.0, 640.0)]),
        pose("edit-tool-free", 10.0, '5', &[(1400.0, 955.0), (1560.0, 955.0)]),
        pose("edit-tool-fader", 9.6, '6', &[(790.0, 620.0)]),
        pose("edit-tool-there", 9.6, '6', &[(1000.0, 1023.0), (1130.0, 1023.0)]),
        pose("edit-tool-spike", 8.0, '7', &[(1000.0, 1023.0), (1130.0, 1023.0)]),
        pose("edit-tool-flick", 9.6, '7', &[(790.0, 620.0)]),
        pose("edit-tool-slow", 25.0, '4', &[(1500.0, 1023.0), (1510.0, 1023.0)]),
        pose("edit-tool-row", 17.9, '1', &[(700.0, 900.0), (1200.0, 910.0)]),
        pose("edit-tool-euphoria", 8.0, '8', &[(960.0, 760.0), (1000.0, 420.0)]),
        pose("edit-tool-effects", 8.0, '9', &[(900.0, 1072.0), (1300.0, 1072.0)]),
        pose("edit-tool-tip", 8.0, '4', &[(100.0, 300.0)]),
        pose("edit-tool-wide", 12.6, '4', &[(1010.0, 620.0), (1000.0, 420.0)]),
        pose("edit-tool-list", 8.0, '1', &[(900.0, 35.0), (900.0, 35.0)]),
    ]
}

struct Posed {
    editor: Editor,
    pose: Pose,
    struck: bool,
}

impl Screen for Posed {
    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.editor.update(cx, dt)
    }
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        if !std::mem::replace(&mut self.struck, true) {
            cx.desk.reset();
            cx.desk.key(Press { key: Key::Char(self.pose.key), mods: Mods::NONE, repeat: false });
            let places = self.pose.mouse.clone();
            let click = places.len() > 1 && places[0] == places[1];
            for (i, &p) in places.iter().enumerate() {
                cx.desk.moved(p.into());
                if places.len() > 1 && (i == 0 || click) {
                    cx.desk.button(MouseButton::Left, i == 0);
                }
                // Rests long enough for tooltips.
                (0..2).for_each(|_| {
                    cx.desk.begin_frame();
                    self.editor.draw(cx, &mut Canvas::new(vec2(1920.0, 1200.0)));
                    cx.desk.end_frame(0.5);
                });
            }
        }
        self.editor.draw(cx, c);
    }
}

/// The artwork by itself: `art-back`, `art-front`, `art-logo`, `art-sleeves`, `art-wall`, `art-street`, `art-deck`,
/// `art-needle` and `art-arm`.
struct Artwork(String);

impl Screen for Artwork {
    fn update(&mut self, _: &mut Cx, _: f32) -> Go {
        Go::Stay
    }
    fn draw(&mut self, _: &mut Cx, c: &mut Canvas) {
        let view = |eye, look| Stage { eye, look, ..Default::default() };
        match self.0.as_str() {
            "wall" => c.stage = Some(view(vec3(0.0, 3.3, 20.0), vec3(0.0, 3.3, 0.0))),
            "street" => c.stage = Some(view(vec3(0.6, 1.5, 7.2), vec3(0.3, 2.0, 0.0))),
            "deck" => c.stage = Some(view(vec3(1.9, 1.95, 3.1), vec3(2.55, 1.0, 1.6))),
            "needle" => {
                c.stage = Some(Stage {
                    deck: djc_ui::Deck { arm: 1.0, ..Stage::default().deck },
                    ..view(vec3(2.95, 1.42, 2.55), vec3(2.78, 1.07, 1.80))
                })
            }
            "arm" => c.stage = Some(view(vec3(3.42, 1.62, 2.30), vec3(3.02, 1.09, 1.55))),
            "logo" => {
                c.rect(c.bounds(), 0.0, rgb(0x5a4a60));
                c.print(Print::Logo, Rect::new(60.0, 150.0, 1800.0, 900.0), false, Color::WHITE);
            }
            "sleeves" => (0..15).for_each(|i| {
                c.shape(
                    ShapeKind::Sleeve,
                    Rect::new(20.0 + (i % 5) as f32 * 380.0, 20.0 + (i / 5) as f32 * 390.0, 360.0, 360.0),
                    0.0,
                    [i as f32 * 3.0 + 1.0, 0.0, 0.0, 0.0],
                    Color::WHITE,
                )
            }),
            which => {
                c.rect(c.bounds(), 0.0, rgb(0x5a4a60));
                for i in 0..6 {
                    let r = Rect::new(30.0 + (i % 3) as f32 * 630.0, 5.0 + (i / 3) as f32 * 598.0, 420.0, 588.0);
                    c.print(if which == "back" { Print::Back(i) } else { Print::Front(i) }, r, false, Color::WHITE);
                }
            }
        }
    }
}

/// Camera flight through the street, for `film-street`.
struct Flight(f32);

impl Screen for Flight {
    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.0 += dt;
        // As if a song at 118 BPM were playing.
        cx.street.hear(self.0 as f64 * 118.0 / 60.0);
        Go::Stay
    }
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        const STOPS: [(f32, Spot); 6] = [
            (2.6, Spot::Title),
            (5.2, Spot::Credits),
            (8.0, Spot::Edit),
            (10.4, Spot::Menu),
            (12.8, Spot::Songs),
            (99.0, Spot::Deck),
        ];
        let spot = STOPS.iter().find(|s| self.0 < s.0).map_or(Spot::Deck, |s| s.1);
        cx.street.needle(self.0 > 14.1);
        let dive = (self.0 - 16.6) / DIVE;
        c.stage = Some(if dive > 0.0 { cx.street.dive(dive.min(1.0)) } else { cx.street.at(spot) });
    }
}

/// The editor used by a hand that follows a script, for `film-assist`.
struct Scripted {
    editor: Editor,
    /// Where the pointer is at which second.
    path: Vec<(f32, f32, f32)>,
    clicks: Vec<f32>,
    keys: Vec<(f32, Key, Mods)>,
    t: f32,
}

impl Screen for Scripted {
    fn raw(&self) -> bool {
        true
    }
    fn desktop(&self) -> bool {
        true
    }
    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        let was = self.t;
        self.t += dt;
        let now = was..self.t;
        let i = self.path.partition_point(|p| p.0 <= was).clamp(1, self.path.len() - 1);
        let (a, b) = (self.path[i - 1], self.path[i]);
        // The hand sets off late and arrives in time.
        let k = Ease::InOutCubic.at(1.0 - (b.0 - was) / (b.0 - a.0).clamp(0.01, 0.45));
        cx.desk.moved(vec2(a.1, a.2).lerp(vec2(b.1, b.2), k));
        if self.clicks.iter().any(|t| now.contains(t)) {
            cx.desk.button(MouseButton::Left, true);
            cx.desk.button(MouseButton::Left, false);
        }
        for &(_, key, mods) in self.keys.iter().filter(|k| now.contains(&k.0)) {
            cx.desk.key(Press { key, mods, repeat: false });
        }
        self.editor.update(cx, dt)
    }
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        cx.desk.begin_frame();
        self.editor.draw(cx, c);
        cx.desk.end_frame(1.0 / 60.0);
        let p = cx.desk.pointer;
        let pressed = self.clicks.iter().any(|t| (0.0..0.15).contains(&(self.t - t)));
        c.circle(p, if pressed { 15.0 } else { 10.0 }, Paint::from(Color::WHITE.fade(0.85)).stroke(3.0, rgb(0x0c080b)));
    }
}

/// Films the game while `press` supplies the input. Needs ffmpeg.
fn film(
    out: &Path,
    name: &str,
    renderer: &mut Renderer,
    app: &mut App,
    canvas: &mut Canvas,
    seconds: f32,
    mut press: impl FnMut(&mut App, f32) -> Vec<Event>,
) -> anyhow::Result<()> {
    let rate = if name.starts_with("film-disc-") { 30 } else { 60 };
    let path = out.join(format!("{name}.mp4"));
    let silent = out.join(format!("{name}-silent.mp4"));
    let mut coder = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{}x{}", SIZE.0, SIZE.1),
            "-r",
            &rate.to_string(),
            "-i",
            "-",
        ])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "19",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(&silent)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .context("ffmpeg is needed for films")?;
    app.cx.street.still = false;
    let mut pipe = coder.stdin.take().expect("asked for it");
    let (images, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(30);
    let writer = std::thread::spawn(move || rx.into_iter().try_for_each(|image| pipe.write_all(&image)));
    app.cx.audio.record();
    let began = std::time::Instant::now();
    for i in 0..(seconds * rate as f32) as u32 {
        // Songs run on the real clock, so the film must too.
        let due = std::time::Duration::from_secs_f32(i as f32 / rate as f32);
        std::thread::sleep(due.saturating_sub(began.elapsed()));
        app.cx.audio.update();
        let events = press(app, i as f32 / rate as f32);
        app.step(&events, 1.0 / rate as f32);
        app.draw(canvas, SIZE);
        let shift = app.shift();
        let image = renderer.capture(canvas, &mut app.cx.fonts, shift)?;
        if images.send(image.rgba).is_err() {
            break;
        }
    }
    let late = began.elapsed().as_secs_f32() - seconds;
    if late > 0.1 {
        println!("too slow by {late:.1} s, so the sound does not fit");
    }
    app.cx.street.still = true;
    drop(images);
    writer.join().expect("writing does not panic")?;
    anyhow::ensure!(coder.wait()?.success(), "ffmpeg failed");
    // Add the sound.
    let mut mix = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&silent)
        .args([
            "-f",
            "f32le",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-i",
            "-",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "256k",
            "-shortest",
            "-movflags",
            "+faststart",
        ])
        .arg(&path)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let sound: Vec<u8> = app.cx.audio.recorded().iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    // -shortest may close the pipe early.
    _ = mix.stdin.take().expect("asked for it").write_all(&sound);
    anyhow::ensure!(mix.wait()?.success(), "ffmpeg failed");
    std::fs::remove_file(&silent)?;
    println!("{}", path.display());
    Ok(())
}

/// The change of screens in the name of a picture or film.
fn style(name: &str) -> djc_gfx::Style {
    use djc_gfx::Style::*;
    [
        ("roll", Roll),
        ("tear", Tear),
        ("spin", Spin),
        ("crate", Crate),
        ("ripple", Ripple),
        ("flare", Flare),
        ("glass", Glass),
        ("ridges", Ridges),
    ]
    .into_iter()
    .find(|s| name.contains(s.0))
    .map_or(Sort, |s| s.1)
}

/// A new best score on a board with others. Uses a temporary file, so the real scores stay untouched.
fn best_run(cx: &mut Cx, song: &djc_song::Song) -> anyhow::Result<Results> {
    let file = std::env::temp_dir().join(format!("djclone-picture-{}.json", std::process::id()));
    let mut scores = djc_song::ScoreBook::open(&file);
    let all = Stats {
        score: 1_284_350,
        notes_hit: 240,
        notes_total: 240,
        fades_hit: 20,
        fades_total: 20,
        perfects: 212,
        best_streak: 260,
        stars: 5,
        mean_error: -0.0021,
    };
    for (name, k) in [("KIT", 0.91), ("MO", 0.84), ("DJ", 0.62), ("KIT", 0.55), ("SAM", 0.31)] {
        let run = Stats { score: (all.score as f64 * k) as u32, stars: (k * 5.0) as u32, notes_hit: 200, ..all };
        // Only a name: nothing is played from this board.
        let replay = (k > 0.6).then(|| "picture.replay".into());
        let entry = djc_song::ScoreEntry { replay, ..djc_song::ScoreEntry::new(name, &run) };
        scores.add(&song.id, Difficulty::Hard, 7, entry, None)?;
    }
    let placement = scores.add(&song.id, Difficulty::Hard, 7, djc_song::ScoreEntry::new("YOU", &all), None)?;
    _ = std::fs::remove_file(&file);
    cx.scores = scores;
    Ok(Results::new(song.clone(), Difficulty::Hard, 7, all, Mode::Player).placed(placement))
}

/// The bot's run as if a player had recorded it.
fn recording(song: &Song) -> anyhow::Result<(djc_song::ScoreEntry, djc_core::Replay)> {
    let chart = std::sync::Arc::new(song.compiled(Difficulty::Hard)?.0);
    let mut s = djc_core::Session::new(chart.clone(), djc_core::Rules::for_difficulty(Difficulty::Hard));
    let mut recorder = djc_core::Recorder::default();
    djc_core::perfect_run(&chart).into_iter().for_each(|i| recorder.input(&mut s, i));
    recorder.advance(&mut s, chart.end + 1.0);
    Ok((djc_song::ScoreEntry::new("DJ", &s.stats()), recorder.finish()))
}

/// A performance frozen at one moment.
struct Still(Play);

impl Screen for Still {
    fn update(&mut self, _: &mut Cx, _: f32) -> Go {
        Go::Stay
    }
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        self.0.draw(cx, c);
    }
}

/// A performance that advances exactly one frame of the film at a time.
struct Reel(Play, f64);

impl Screen for Reel {
    fn song(&self) -> bool {
        true
    }
    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.1 += dt as f64;
        self.0.skip_to(cx, self.1);
        Go::Stay
    }
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        self.0.draw(cx, c);
    }
}

fn mix_spec(spec: &str) -> anyhow::Result<(&str, Difficulty, f64)> {
    let (rest, length) = spec.rsplit_once('-').context("missing duration")?;
    let (id, level) = rest.rsplit_once('-').context("missing difficulty")?;
    let difficulty = Difficulty::ALL.into_iter().find(|d| d.file_stem() == level).context("unknown difficulty")?;
    let seconds: f64 = length.parse()?;
    anyhow::ensure!(seconds.is_finite() && (0.0..=7200.0).contains(&seconds), "invalid capture time");
    Ok((id, difficulty, seconds))
}

pub fn run(root: &Path, out: &Path, names: &[String]) -> anyhow::Result<()> {
    std::fs::create_dir_all(out)?;
    let mut cx = Cx::new(root, true)?;
    if let Some(speed) = names.iter().find_map(|n| n.strip_prefix("speed-")) {
        let speed: f32 = speed.parse()?;
        anyhow::ensure!((0.5..=2.5).contains(&speed), "invalid lane speed");
        cx.settings.lane_speed = speed;
    }
    let art = root.join("assets/art");
    let (mut renderer, mut drawn) = (Renderer::headless(SIZE, &art)?, SIZE);
    println!("{}", renderer.adapter);
    let shots = shots(&mut cx, out, names)?;
    let mut canvas = Canvas::new(vec2(1920.0, 1200.0));
    let mut app = App::new(cx, Box::new(Title::default()));
    // `flat`: with the 3D background turned off.
    app.cx.settings.street = !names.iter().any(|n| n == "flat");
    // The parts of the loading screen, which `tools/loading_art.py` puts together.
    if names.iter().any(|n| n == "loading-parts") {
        for (i, full) in [false, true].into_iter().enumerate() {
            canvas.scope(|c| {
                c.translate(0.0, 360.0 * i as f32);
                crate::look::loading(c, &mut app.cx.fonts, full);
            });
        }
        let image = renderer.capture(&canvas, &mut app.cx.fonts, None)?;
        image::save_buffer(
            out.join("loading-parts.png"),
            &image.rgba,
            image.width,
            image.height,
            image::ColorType::Rgba8,
        )?;
    }
    for shot in shots {
        app.show(shot.screen);
        for _ in 0..(shot.settle * 120.0) as u32 {
            app.step(&[], 1.0 / 120.0);
        }
        let size = if shot.name.ends_with("-wide") { WIDE } else { SIZE };
        if size != drawn {
            (renderer, drawn) = (Renderer::headless(size, &art)?, size);
            // The new renderer needs the glyph atlas uploaded again.
            app.cx.fonts.dirty = true;
        }
        app.draw(&mut canvas, size);
        let image = renderer.capture(&canvas, &mut app.cx.fonts, None)?;
        let path = out.join(format!("{}.png", shot.name));
        image::save_buffer(&path, &image.rgba, image.width, image.height, image::ColorType::Rgba8)?;
        println!("{} ({} shapes)", path.display(), canvas.shapes.len());
    }
    if names.iter().any(|n| n == "film-street") {
        app.show(Box::new(Flight(0.0)));
        film(out, "film-street", &mut renderer, &mut app, &mut canvas, 17.7, |_, _| vec![])?;
    }
    // Milliseconds per frame, including the wait for the GPU and the copy back into memory.
    if names.iter().any(|n| n == "speed") {
        app.show(Box::new(MainMenu::new()));
        let mut frames = |app: &mut App, n: u32| -> anyhow::Result<f32> {
            let began = std::time::Instant::now();
            for _ in 0..n {
                app.step(&[], 1.0 / 120.0);
                app.draw(&mut canvas, SIZE);
                renderer.capture(&canvas, &mut app.cx.fonts, None)?;
            }
            Ok(began.elapsed().as_secs_f32() * 1000.0 / n as f32)
        };
        let song = sampler_song(out)?;
        let mut play = Play::new(&mut app.cx, &song, Difficulty::Hard, Mode::Demo)?;
        play.skip_to(&mut app.cx, 10.4);
        frames(&mut app, 60)?;
        let with = frames(&mut app, 240)?;
        app.cx.settings.street = false;
        println!("menu {with:.2} ms, without the street {:.2} ms", frames(&mut app, 240)?);
        app.cx.settings.street = true;
        app.show(Box::new(Still(play)));
        frames(&mut app, 60)?;
        let with = frames(&mut app, 240)?;
        app.cx.settings.backdrop = false;
        println!("song {with:.2} ms, without the background {:.2} ms", frames(&mut app, 240)?);
        app.cx.settings.backdrop = true;
    }
    // An off-center fader on entry, a full sweep each way and a return to
    // the middle. The song preview should keep playing without restarting.
    if names.iter().any(|n| n == "film-difficulty") {
        let first = app
            .cx
            .library
            .songs
            .iter()
            .position(|s| s.id == "djh1-331")
            .or_else(|| app.cx.library.songs.iter().position(|s| s.file.charts.len() == 4))
            .context("no song with four difficulties")?;
        app.cx.settings.difficulty = Difficulty::Medium;
        let select = SongSelect::for_film(&mut app.cx, first);
        app.show(Box::new(select));
        let mut deck = djc_input::Decoder::new(Source::Pad(0));
        let mut keyboard = false;
        film(out, "film-difficulty", &mut renderer, &mut app, &mut canvas, 12.0, |_, t| {
            let sweep = |at: f32, length: f32| ((t - at) / length).clamp(0.0, 1.0);
            let position =
                1.0 - 2.0 * sweep(1.8, 1.4) + 2.0 * sweep(3.8, 3.3) - 2.0 * sweep(8.0, 1.6) + sweep(10.1, 0.8);
            let raw = djc_input::RawPad { fader: (position * 32768.0) as i16, ..Default::default() };
            let mut events = vec![];
            deck.sample(raw, djc_platform::host_time(), &djc_input::Calibration::default(), |e| events.push(e));
            if !keyboard && t >= 11.0 {
                keyboard = true;
                events.extend([true, false].map(|down| Event {
                    source: Source::Keyboard,
                    time: djc_platform::host_time(),
                    kind: Kind::Button { button: Button::Right, down },
                }));
            }
            events
        })?;
    }
    // Rotate a simulated absolute dial through a full wrap and back.
    // Send the readings through the same decoder and menu as a real turntable.
    if names.iter().any(|n| n == "film-alphabet") {
        let select = SongSelect::for_film(&mut app.cx, 0);
        app.show(Box::new(select));
        let mut deck = djc_input::Decoder::new(Source::Pad(0));
        film(out, "film-alphabet", &mut renderer, &mut app, &mut canvas, 16.0, |_, t| {
            let sweep = |at: f32, length: f32| ((t - at) / length).clamp(0.0, 1.0);
            let turns = (4.2 * sweep(1.3, 1.9) + 18.0 * sweep(4.8, 3.3) + 9.0 * sweep(9.6, 2.6)
                - 3.6 * sweep(13.0, 1.0))
                / 26.0;
            let effects = (turns * 65536.0).round() as i32 as i16;
            let raw = djc_input::RawPad { effects, ..Default::default() };
            let mut events = vec![];
            deck.sample(raw, djc_platform::host_time(), &djc_input::Calibration::default(), |e| events.push(e));
            events
        })?;
    }
    // Cross a section divider, hear the preview, then use the same player input
    // path as a real controller. Keep the capture isolated from settings and scores.
    for name in names.iter().filter(|n| n.starts_with("film-disc-") || n.starts_with("film-mix-")) {
        let songs = &app.cx.library.songs;
        // film-mix-<song id>-<difficulty>-<seconds> records one specific chart.
        let (index, difficulty, seconds, back) = if let Some(spec) = name.strip_prefix("film-mix-") {
            let (id, difficulty, length) = mix_spec(spec)?;
            let index = songs.iter().position(|s| s.id == id).context("unknown mix")?;
            (index, difficulty, length as f32, 0)
        } else {
            let (game, back) = match name.as_str() {
                "film-disc-1" => ("DJ Hero", 2),
                "film-disc-2" => ("DJ Hero 2", 1),
                _ => anyhow::bail!("expected film-disc-1 or film-disc-2"),
            };
            let index = songs
                .iter()
                .position(|s| s.disc_game() == Some(game))
                .with_context(|| format!("no {game} mixes beside the executable"))?;
            (index, Difficulty::Hard, 25.0, back)
        };
        app.cx.settings.difficulty = difficulty;
        let chart = songs[index].compiled(difficulty)?.0;
        let mut inputs = djc_core::perfect_run(&chart);
        // Exercise the crossfader in an open section with no authored moves.
        for &(start, end) in &chart.free_fader {
            if chart.fader.iter().any(|f| (start..end).contains(&f.time)) {
                continue;
            }
            let positions = [FaderPos::Left, FaderPos::Center, FaderPos::Right, FaderPos::Center];
            let mut t = start + 0.55;
            let mut index = 0;
            while t < end - 0.35 {
                inputs.push(djc_core::Input { time: t, action: djc_core::Action::Fader(positions[index % 4]) });
                index += 1;
                t += 0.75;
            }
            if index > 0 {
                inputs.push(djc_core::Input {
                    time: end - 0.15,
                    action: djc_core::Action::Fader(chart.fader_at(end - 0.15)),
                });
            }
        }
        inputs.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut inputs = inputs.into_iter().peekable();
        let first = index.saturating_sub(back);
        let select = SongSelect::for_film(&mut app.cx, first);
        app.show(Box::new(select));
        let mut cursor = first;
        let mut fader = 0.0;
        let mut started = false;
        film(out, name, &mut renderer, &mut app, &mut canvas, seconds, |app, t| {
            use djc_core::Action;
            let now = djc_platform::host_time();
            let event = |kind, time| Event { time, source: Source::Pad(0), kind };
            let tap = |button| {
                vec![event(Kind::Button { button, down: true }, now), event(Kind::Button { button, down: false }, now)]
            };
            if cursor < index && t >= 2.0 + (cursor - first) as f32 * 0.45 {
                cursor += 1;
                return tap(Button::Down);
            }
            if !started {
                if t < if back == 0 { 1.5 } else { 6.5 } {
                    return vec![];
                }
                started = true;
                return tap(Button::Green);
            }
            if app.cx.audio.current().is_none() {
                return vec![event(Kind::Fader { position: 0.0, delta: 0.0, zone: FaderPos::Center }, now)];
            }
            let at = app.cx.audio.clock().at(now);
            let mut events = Vec::new();
            while let Some(i) = inputs.next_if(|i| i.time <= at) {
                let kind = match i.action {
                    Action::Down(lane) | Action::Up(lane) => Kind::Button {
                        button: [Button::Green, Button::Red, Button::Blue][lane.index()],
                        down: matches!(i.action, Action::Down(_)),
                    },
                    Action::Motion(m) => Kind::Platter { raw: m.signum() * m.abs().max(2), dt: 0.01 },
                    Action::Fader(zone) => {
                        let position = zone as i32 as f32 - 1.0;
                        let delta = position - fader;
                        fader = position;
                        Kind::Fader { position, delta, zone }
                    }
                    Action::Dial(x) => Kind::Effects(x),
                    Action::Euphoria | Action::Rewind => continue,
                };
                events.push(event(kind, now + i.time - at));
            }
            events
        })?;
    }
    // The first song from a moment on, such as `film-song-108`, for 26 seconds.
    for name in names.iter().filter(|n| n.starts_with("film-song-")) {
        let from: f64 = name[10..].parse()?;
        let song = app.cx.library.songs.first().context("there is no song")?.clone();
        let difficulty =
            Difficulty::ALL.into_iter().find(|d| song.compiled(*d).is_ok()).context("nobody can play this")?;
        let mut play = Play::new(&mut app.cx, &song, difficulty, Mode::Demo)?;
        play.skip_to(&mut app.cx, from);
        app.show(Box::new(Reel(play, from)));
        film(out, name, &mut renderer, &mut app, &mut canvas, 26.0, |_, _| vec![])?;
    }
    // The first song with its real sound, played by the bot. Then euphoria, mistakes and a rewind at given times, such
    // as `film-live-40-10-20-22-30`: length, euphoria, mistakes from and to, rewind.
    for name in names.iter().filter(|n| n.starts_with("film-live-")) {
        let times = name[10..].split('-').map(str::parse).collect::<Result<Vec<f64>, _>>()?;
        let [length, euphoria, from, to, rewind] = times[..] else { anyhow::bail!("{name} needs five times") };
        let song = app.cx.library.songs.first().context("there is no song")?.clone();
        let difficulty =
            Difficulty::ALL.into_iter().rev().find(|d| song.compiled(*d).is_ok()).context("nobody can play this")?;
        let mut play = Play::new(&mut app.cx, &song, difficulty, Mode::Demo)?;
        play.slip(from, to);
        play.press(euphoria, djc_core::Action::Euphoria);
        play.press(rewind, djc_core::Action::Rewind);
        app.show(Box::new(play));
        film(out, name, &mut renderer, &mut app, &mut canvas, length as f32, |_, _| vec![])?;
    }
    // Assisted mapping with the first song that has two recordings, from its start on.
    if names.iter().any(|n| n == "film-assist") {
        let two = |d: &Path| Document::open(d).is_ok_and(|d| d.project().sources.len() > 1);
        let dir = app.cx.library.songs.iter().map(|s| s.dir.clone()).find(|d| two(d)).context("there is no mix")?;
        // As a player sees it, with everything loaded in the background.
        app.cx.offline = false;
        let mut editor = Editor::new(&mut app.cx, Document::open(&dir)?);
        editor = editor.at(&mut app.cx, Tab::Compose, 0.0);
        let key = |t, c| (t, Key::Char(c), Mods::NONE);
        app.show(Box::new(Scripted {
            editor,
            path: vec![(0.0, 960.0, 700.0), (2.0, 1670.0, 205.0), (99.0, 1670.0, 205.0)],
            clicks: vec![15.5],
            keys: vec![key(0.6, 'a'), key(18.5, 'p')],
            t: 0.0,
        }));
        film(out, "film-assist", &mut renderer, &mut app, &mut canvas, 28.0, |_, _| vec![])?;
        app.cx.offline = true;
    }
    // From the title through the menus into a song.
    if names.iter().any(|n| n == "film-menus") {
        use Button::*;
        let keys = [
            (2.2, Confirm),
            (3.7, Down),
            (4.3, Down),
            (4.9, Down),
            (5.6, Confirm),
            (7.0, Down),
            (7.5, Down),
            (8.3, Back),
            (9.6, Down),
            (10.2, Confirm),
            (11.7, Back),
            (12.9, Down),
            (13.2, Down),
            (13.7, Confirm),
            (15.8, Right),
            (16.4, Left),
            (17.3, Confirm),
        ];
        let mut left = keys.into_iter().peekable();
        app.cx.street = crate::street::Street::new(false);
        app.cx.tune = crate::tune::Tune::load(root, app.cx.audio.sample_rate());
        app.cx.tune.ready();
        app.show(Box::new(Title::default()));
        film(out, "film-menus", &mut renderer, &mut app, &mut canvas, 27.0, |_, t| {
            let mut now = vec![];
            while let Some((_, button)) = left.next_if(|k| k.0 <= t) {
                now.extend([true, false].map(|down| Event {
                    time: 0.0,
                    source: Source::Keyboard,
                    kind: Kind::Button { button, down },
                }));
            }
            now
        })?;
    }
    // One change of screens a few times, such as `film-shift-drop`.
    for name in names.iter().filter(|n| n.starts_with("film-shift-")) {
        use Button::*;
        let mut left =
            [(1.2, Confirm), (3.2, Back), (4.6, Down), (4.9, Down), (5.4, Confirm), (7.4, Back)].into_iter().peekable();
        app.cx.street = crate::street::Street::new(false);
        app.cx.tune = crate::tune::Tune::load(root, app.cx.audio.sample_rate());
        app.cx.tune.ready();
        app.only = Some(style(name));
        app.show(Box::new(MainMenu::new()));
        film(out, name, &mut renderer, &mut app, &mut canvas, 9.2, |_, t| {
            let mut now = vec![];
            while let Some((_, button)) = left.next_if(|k| k.0 <= t) {
                now.extend([true, false].map(|down| Event {
                    time: 0.0,
                    source: Source::Keyboard,
                    kind: Kind::Button { button, down },
                }));
            }
            now
        })?;
        app.only = None;
    }
    if names.iter().any(|n| n == "film-results") {
        let song = app.cx.library.songs.first().context("there is no song to show")?.clone();
        let results = best_run(&mut app.cx, &song)?;
        app.cx.audio.stop(0.0);
        app.show(Box::new(results));
        film(out, "film-results", &mut renderer, &mut app, &mut canvas, 10.0, |_, _| vec![])?;
    }
    // Moments between two screens, such as `shift-0.30`; `shift-back-0.30` is the way back.
    for name in names.iter().filter(|n| n.starts_with("shift-")) {
        let back = name.starts_with("shift-back-");
        let style = style(name);
        let t = name.rsplit('-').next().unwrap_or_default().parse()?;
        let mut picture = |app: &mut App, screen: Box<dyn Screen>, shift| {
            app.show(screen);
            (0..120).for_each(|_| app.step(&[], 1.0 / 120.0));
            app.draw(&mut canvas, SIZE);
            renderer.capture(&canvas, &mut app.cx.fonts, shift)
        };
        picture(&mut app, Box::new(MainMenu::new()), None)?;
        let songs = SongSelect::new(&mut app.cx);
        let image = picture(&mut app, Box::new(songs), Some(djc_gfx::Shift { number: 1, t, style, back }))?;
        image::save_buffer(
            out.join(format!("{name}.png")),
            &image.rgba,
            image.width,
            image.height,
            image::ColorType::Rgba8,
        )?;
    }
    Ok(())
}
