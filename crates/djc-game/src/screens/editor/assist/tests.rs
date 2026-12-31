//! Assisted mapping driven by mouse and keys, with two songs at 180 BPM whose stems are known already.

use super::draw::{card_at, section_at};
use super::*;
use crate::app::Cx;
use crate::screens::editor::tests::Rig;
use djc_core::{Lane, Note, NoteKind, TempoMap};
use djc_edit::mix::{BAR, fader_at};
use djc_edit::moves::SECTION;
use djc_edit::{Document, NewSong, NewSource, Sheet, Timed};
use djc_ui::{Canvas, vec2};
use std::f64::consts::TAU;
use std::path::Path;
use std::time::Duration;

const BPM: f64 = 180.0;
/// Bars in both songs.
const BARS: i32 = 16;
const BEAT: f64 = 60.0 / BPM;

/// Drums, bass, vocals and the rest of a song. Song A sings in the first half of every bar, song B in the second. Each
/// stem has a pitch of its own, and the songs get louder in the middle.
fn stems_of(song: usize) -> [Clip; 4] {
    let rate = 48_000;
    let count = (BARS as f64 * 4.0 * BEAT * rate as f64) as usize;
    std::array::from_fn(|part| {
        let pitch = [90.0, 140.0, 620.0, 1330.0][part] * if song == 0 { 1.0 } else { 1.37 };
        let frames = (0..count).map(|i| {
            let t = i as f64 / rate as f64;
            let beat = t / BEAT;
            let since = beat.fract() * BEAT;
            let sings = (beat.rem_euclid(4.0) < 2.0) == (song == 0);
            let loud = match part {
                0 | 1 => (-since * 14.0).exp(),
                2 if sings => (-(beat * 2.0).fract() * 1.4).exp(),
                2 => 0.0,
                _ => 0.4 + 0.6 * (-(beat * 2.0).fract() * 3.0).exp(),
            };
            let full = if (4.0..12.0).contains(&(beat / 4.0)) { 1.0 } else { 0.35 };
            [((t * pitch * TAU).sin() * loud * full * 0.2) as f32; 2]
        });
        Clip { rate, frames: frames.collect() }
    })
}

/// The songs, split already.
fn songs(root: &Path) -> Vec<NewSource> {
    ["a", "b"]
        .iter()
        .enumerate()
        .map(|(song, name)| {
            let stems = stems_of(song);
            let audio = root.join(format!("{name}.wav"));
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(&audio, spec).unwrap();
            for i in 0..stems[0].frames.len() {
                w.write_sample((stems.iter().map(|s| s.frames[i][0]).sum::<f32>() * 32_000.0) as i16).unwrap();
            }
            w.finalize().unwrap();
            // Where the stem splitter keeps what it has made.
            let bytes = std::fs::read(&audio).unwrap();
            let hash =
                bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
            let dir = root.join(format!("userdata/cache/{hash:016x}"));
            std::fs::create_dir_all(&dir).unwrap();
            for (clip, part) in stems.iter().zip(["drums", "bass", "vocals", "other"]) {
                clip.store(&dir.join(format!("{part}.clip"))).unwrap();
            }
            NewSource {
                audio,
                title: name.to_string(),
                artist: name.to_string(),
                tempo: TempoMap::constant(BPM, 0.0),
                length: BARS as f64 * 4.0 * BEAT,
                timed: Timed::Hand,
                unsure: vec![],
            }
        })
        .collect()
}

impl Rig {
    /// `count` songs, with empty charts for Medium and Expert.
    fn helped(name: &str, count: usize) -> Self {
        let root = std::env::temp_dir().join(format!("djclone-assist-{}-{name}", std::process::id()));
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let sources = songs(&root).into_iter().take(count).collect();
        let mut doc = Document::create(&root.join("songs"), NewSong { sources, charter: String::new() }).unwrap();
        doc.edit("Empty charts", |p| {
            let empty = || Sheet { level: 5, chart: Arc::default() };
            p.charts = [(Difficulty::Medium, empty()), (Difficulty::Expert, empty())].into();
        });
        doc.settle();
        let mut cx = Cx::new(&root, true).unwrap();
        let mut ed = Editor::new(&mut cx, doc).at(&mut cx, Tab::Compose, 0.0);
        ed.difficulty = Difficulty::Expert;
        let mut rig = Self { cx, ed, c: Canvas::new(vec2(1920.0, 1200.0)), root };
        (0..4).for_each(|_| rig.frame());
        rig
    }
    /// In the mode, and paused, so that nothing depends on time.
    fn still(name: &str) -> Self {
        let mut r = Self::helped(name, 2);
        r.press_key('a');
        (0..4).for_each(|_| r.frame());
        assert!(r.ed.transport.playing(), "it starts to play");
        r.key(Key::Space, Mods::NONE);
        assert!(!r.ed.transport.playing());
        r
    }
    fn press_key(&mut self, c: char) {
        self.key(Key::Char(c), Mods::NONE);
    }
    fn a(&self) -> &Assist {
        self.ed.assist.as_ref().expect("the mode is open")
    }
    fn project(&self) -> &Project {
        self.ed.doc.project()
    }
    fn notes_of(&self, d: Difficulty, spot: usize) -> usize {
        self.a().board().unwrap().notes_in(spot, &self.project().charts[&d].chart)
    }
    fn section(&self) -> (usize, Option<Move>) {
        (self.a().here, self.a().armed)
    }
    fn seconds(&self, tick: Tick) -> f64 {
        self.ed.tempo().seconds(tick)
    }
}

#[test]
fn it_opens_with_a_key_and_plays_a_first_idea() {
    let mut r = Rig::helped("opens", 2);
    let before = r.project().clone();
    r.press_key('a');
    (0..4).for_each(|_| r.frame());
    let a = r.a();
    assert_eq!((a.count.len(), a.choices.len(), a.page().len()), (4, 16, 8));
    assert_eq!(r.section(), (0, Some(a.choices[0])));
    assert_eq!(r.ed.transport.around(), Some((r.seconds(0), r.seconds(SECTION))));
    assert!(r.ed.transport.playing());
    // Heard and seen, but not in the song.
    assert_eq!(*r.project(), before);
    let made = a.board().unwrap().make(0, a.choices[0], [0; 2]);
    let shown = r.ed.auto.as_ref().unwrap().1.chart().notes.len();
    assert_eq!(shown, made.chart(Difficulty::Expert).notes.len() * (1 + LAPS), "a few laps of it");
    assert_ne!(a.mix(), before.mix.as_ref());
    assert!(r.ed.transport.music.as_ref().unwrap().around.is_some());
    r.key(Key::Escape, Mods::NONE);
    assert!(r.ed.assist.is_none() && !r.ed.transport.playing() && r.ed.transport.around().is_none());
    assert_eq!(*r.project(), before);
    assert_eq!(r.ed.auto.as_ref().unwrap().1.chart().notes.len(), 0);
}

#[test]
fn hovering_plays_and_a_click_places() {
    let mut r = Rig::still("mouse");
    let before = r.project().clone();
    r.go(card_at(4));
    let what = r.a().choices[4];
    assert_eq!(r.section(), (0, Some(what)));
    assert_eq!(*r.project(), before, "only heard");
    r.click(card_at(4));
    assert_eq!(r.a().placed[0], Some(what));
    for d in [Difficulty::Medium, Difficulty::Expert] {
        assert!(r.notes_of(d, 0) > 0, "in every difficulty");
        assert_eq!(r.notes_of(d, 1), 0);
    }
    // On to the next one, where the card under the pointer plays already.
    assert_eq!(r.section(), (1, Some(r.a().choices[4])));
    assert!((r.ed.transport.at() - r.seconds(SECTION)).abs() < 1e-6);
    // One step back takes everything back, and returns there.
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(*r.project(), before);
    assert_eq!(r.a().here, 0);
    r.key(Key::Char('y'), Mods::CTRL);
    assert_eq!(r.a().placed[0], Some(what));
}

#[test]
fn a_double_click_places_once() {
    let mut r = Rig::still("double");
    r.go(card_at(2));
    r.click(card_at(2));
    r.click(card_at(2));
    assert_eq!(r.a().here, 1);
    assert!(r.a().placed[0].is_some() && r.a().placed[1].is_none());
    // A moment later it counts again.
    r.cx.desk.end_frame(1.0);
    r.click(card_at(2));
    assert!(r.a().placed[1].is_some());
}

#[test]
fn it_works_without_the_mouse() {
    let mut r = Rig::still("keys");
    r.press_key('3');
    let what = r.a().choices[2];
    assert_eq!(r.section(), (0, Some(what)));
    r.press_key('3');
    assert_eq!((r.a().placed[0], r.section()), (Some(what), (1, Some(r.a().choices[0]))));
    // The first suggestion is good.
    let first = r.a().choices[0];
    r.key(Key::Enter, Mods::NONE);
    assert_eq!((r.a().placed[1], r.a().here), (Some(first), 2));
    // Back over the ones that are done, which play as they are.
    r.key(Key::Left, Mods::NONE);
    assert_eq!(r.section(), (1, None));
    r.key(Key::Left, Mods::NONE);
    r.key(Key::Left, Mods::NONE);
    assert_eq!(r.section(), (0, None));
    // The rest of the moves.
    r.press_key('m');
    assert_eq!(r.a().page().len(), 8);
    let late = r.a().page()[5];
    r.press_key('6');
    r.press_key('6');
    assert_eq!((r.a().placed[0], r.a().here), (Some(late), 2), "replaced, and on to the next empty one");
    r.press_key('5');
    r.press_key('0');
    assert_eq!(r.section(), (2, None), "as it is");
    // What was undone is offered again, wherever that was.
    r.press_key('2');
    r.press_key('2');
    let third = r.a().placed[2];
    assert_eq!((third.is_some(), r.a().here), (true, 3));
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(r.section(), (2, third));
    r.press_key('z');
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!((r.a().here, r.a().placed[0]), (0, Some(what)));
}

#[test]
fn undo_returns_past_sections_that_were_left_out() {
    let mut r = Rig::still("undo");
    r.key(Key::Enter, Mods::NONE);
    r.key(Key::Right, Mods::NONE);
    r.key(Key::Enter, Mods::NONE);
    assert_eq!((r.a().placed[1].is_none(), r.a().placed[2].is_some()), (true, true));
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(r.a().here, 2);
}

#[test]
fn sections_can_be_clicked_and_the_wheel_changes_samples() {
    let mut r = Rig::still("strip");
    r.click(section_at(2, 4));
    assert_eq!(r.a().here, 2);
    r.go(section_at(2, 4));
    r.cx.desk.wheel(1.0);
    r.frame();
    assert_eq!(r.a().here, 1);
    // Over a card that uses samples.
    let slot = (0..8)
        .find(|&i| r.a().board().unwrap().make(1, r.a().choices[i], [0; 2]).samples[1])
        .expect("one of them uses song B");
    r.go(card_at(slot));
    // It is made in the frame after.
    r.frame();
    let mix = r.a().mix().unwrap().clone();
    let at = r.ed.transport.at();
    r.cx.desk.wheel(-1.0);
    r.frame();
    r.frame();
    assert_eq!(r.a().taste.iter().sum::<usize>(), 1);
    assert_ne!(*r.a().mix().unwrap(), mix, "it is heard at once");
    assert_eq!(r.ed.transport.at(), at, "the playhead stays");
    r.key(Key::Char('w'), Mods::SHIFT);
    r.key(Key::Char('q'), Mods::SHIFT);
    r.press_key('q');
    let taste = r.a().taste;
    // The choice is kept for the next sections.
    r.key(Key::Enter, Mods::NONE);
    assert_eq!(r.a().taste, taste);
}

#[test]
fn the_last_one_plays_the_whole_song() {
    let mut r = Rig::still("whole");
    (0..4).for_each(|_| r.key(Key::Enter, Mods::NONE));
    assert!(r.a().placed.iter().all(Option::is_some), "{:?}", r.a().placed);
    let different: std::collections::HashSet<_> = r.a().placed.iter().collect();
    assert_eq!(different.len(), 4, "the first suggestions differ");
    assert!(r.a().all && r.ed.transport.playing() && r.ed.transport.around().is_none());
    assert!(r.ed.transport.at() < 0.5, "from the start");
    // Passing over a card does not end it, choosing one does.
    r.go(card_at(1));
    assert!(r.a().all);
    r.press_key('2');
    assert_eq!((r.a().all, r.a().armed), (false, Some(r.a().choices[1])));
    // Everything that was made can be saved and played.
    r.key(Key::Char('s'), Mods::CTRL);
    (0..6).for_each(|_| r.frame());
    assert!(r.project().problems().iter().all(|p| !p.blocks), "{:?}", r.project().problems());
    let song = djc_song::Song::open(r.ed.doc.dir()).unwrap();
    assert!(song.compiled(Difficulty::Medium).is_ok() && song.compiled(Difficulty::Expert).is_ok());
    let modified = |r: &Rig| std::fs::metadata(r.ed.doc.dir().join("cache/rendered.txt")).unwrap().modified().unwrap();
    let once = modified(&r);
    r.key(Key::Char('s'), Mods::CTRL);
    (0..6).for_each(|_| r.frame());
    assert_eq!(modified(&r), once, "the same sound is not written again");
}

#[test]
fn notes_made_by_hand_are_respected() {
    let mut r = Rig::helped("hand", 2);
    let mine = Note { tick: SECTION + BAR, lane: Lane::Blue, kind: NoteKind::Tap };
    r.ed.doc.edit("Tap", |p| Arc::make_mut(&mut p.charts.get_mut(&Difficulty::Expert).unwrap().chart).notes.push(mine));
    r.press_key('a');
    (0..4).for_each(|_| r.frame());
    r.key(Key::Space, Mods::NONE);
    r.key(Key::Enter, Mods::NONE);
    assert_eq!(r.a().here, 2, "a section that has notes is left out");
    r.key(Key::Left, Mods::NONE);
    assert_eq!((r.section(), r.a().count[1], r.a().placed[1]), ((1, None), 1, None), "it plays as it is");
    r.key(Key::Enter, Mods::NONE);
    assert_eq!(r.a().count[1], 1, "nothing was chosen yet");
    r.press_key('1');
    r.press_key('1');
    assert!(r.a().placed[1].is_some());
    r.key(Key::Char('z'), Mods::CTRL);
    assert!(r.project().charts[&Difficulty::Expert].chart.notes.contains(&mine), "back again");
}

#[test]
fn another_difficulty_is_filled_from_the_moves() {
    let mut r = Rig::helped("fill", 2);
    r.ed.doc.edit("Delete Medium", |p| _ = p.charts.remove(&Difficulty::Medium));
    r.press_key('a');
    (0..4).for_each(|_| r.frame());
    r.key(Key::Space, Mods::NONE);
    (0..3).for_each(|_| r.key(Key::Enter, Mods::NONE));
    let mix = r.project().mix.clone();
    r.ed.doc.edit("Add Hard", |p| _ = p.charts.insert(Difficulty::Hard, Sheet { level: 3, chart: Arc::default() }));
    r.ed.difficulty = Difficulty::Hard;
    r.frame();
    let moves = r.a().fill.as_ref().unwrap();
    assert_eq!((moves.0, moves.1.len()), (Difficulty::Expert, 3));
    r.press_key('f');
    assert!((0..3).all(|i| r.notes_of(Difficulty::Hard, i) > 0));
    assert_eq!((r.notes_of(Difficulty::Hard, 3), r.a().fill.is_none()), (0, true));
    assert_eq!(r.project().mix, mix, "the sound was there already");
}

#[test]
fn it_says_what_is_missing() {
    let mut r = Rig::helped("one", 1);
    r.press_key('a');
    (0..4).for_each(|_| r.frame());
    assert!(matches!(r.ed.obstacle(), Some(Obstacle::Stuck(_, None))), "one song is not enough");
    r.press_key('1');
    r.key(Key::Enter, Mods::NONE);
    r.key(Key::Escape, Mods::NONE);
    assert!(r.ed.assist.is_none() && r.ed.asking.is_none(), "it closes only the mode");
    let mut r = Rig::helped("whole-songs", 2);
    r.press_key('a');
    if let Some(s) = &mut r.ed.sound {
        s.forget_stems();
    }
    assert!(matches!(r.ed.obstacle(), Some(Obstacle::Stuck(_, Some("GO TO MIX")))));
    r.key(Key::F(2), Mods::NONE);
    assert!(r.ed.assist.is_none(), "another tab ends it");
}

/// Plays with a real clock, and looks at what came out of the speakers.
#[test]
fn the_loop_has_no_gap_and_the_next_section_comes_on_a_beat() {
    let mut r = Rig::helped("time", 2);
    r.press_key('a');
    (0..4).for_each(|_| r.frame());
    // Close to the end of the first lap.
    let lap = r.seconds(SECTION);
    r.ed.transport.seek(&mut r.cx, lap - 1.0);
    r.cx.audio.record();
    let mut trace = vec![];
    // Returns when each frame began, and when the last one ended.
    let run = |r: &mut Rig, seconds: f64, trace: &mut Vec<f64>| {
        let begin = std::time::Instant::now();
        let mut times = vec![0.0];
        while begin.elapsed().as_secs_f64() < seconds {
            std::thread::sleep(Duration::from_millis(5));
            r.cx.audio.update();
            r.frame();
            trace.push(r.ed.transport.at());
            times.push(begin.elapsed().as_secs_f64());
        }
        times
    };
    run(&mut r, 1.6, &mut trace);
    let back = trace.windows(2).filter(|w| w[1] < w[0]).count();
    assert_eq!(back, 1, "around once: {trace:?}");
    assert!(trace.iter().all(|&t| t < lap), "never past the end");
    // Placed off the beat. The playhead stays in the section until the next one.
    let what = r.a().armed.unwrap();
    r.key(Key::Enter, Mods::NONE);
    assert_eq!((r.a().placed[0], r.a().here), (Some(what), 1));
    let pressed = r.ed.transport.at();
    assert!(pressed < lap / 2.0, "it did not jump yet");
    trace.clear();
    let times = run(&mut r, 1.2, &mut trace);
    let i = trace.iter().position(|&t| t >= lap).expect("it goes on to the next section");
    let left = if i > 0 { trace[i - 1] } else { pressed };
    assert!(left - pressed < BEAT + 0.2, "soon: pressed at {pressed}, left at {left}");
    // On a busy computer a frame can take long, and the song goes on meanwhile.
    let frames = times[i + 1] - times[i.saturating_sub(1)];
    assert!(trace[i] - lap < 0.25 + frames, "to its start: {}, after {frames} s", trace[i]);
    assert!(r.a().jump.is_none() && r.ed.transport.around() == Some((lap, 2.0 * lap)));
    // The drums hit on every beat, whatever is heard in between. So no jump missed one.
    let sound = r.cx.audio.recorded();
    let loud: Vec<f32> = sound.chunks(480).map(|c| c.iter().map(|f| f[0].abs()).fold(0.0, f32::max)).collect();
    let silent = loud.split(|v| *v > 0.004).map(<[f32]>::len).max().unwrap();
    assert!(silent * 10 < (BEAT * 1000.0) as usize, "{silent} hundredths of a second without a sound");
}

#[test]
fn every_section_change_ends_where_it_should() {
    let mut r = Rig::helped("rush", 2);
    r.press_key('a');
    (0..4).for_each(|_| r.frame());
    let step = |r: &mut Rig, ms: u64| {
        for _ in 0..ms / 5 {
            std::thread::sleep(Duration::from_millis(5));
            r.cx.audio.update();
            r.frame();
        }
    };
    // How far the song is from a clock on the wall that counts beats.
    let phase = |r: &Rig| {
        let now = djc_platform::host_time();
        ((r.cx.audio.clock().at(now) - now) / BEAT).rem_euclid(1.0) * BEAT
    };
    step(&mut r, 400);
    let steady = phase(&r);
    // Faster than the beat, in both directions, and back to where it came from.
    for (keys, pause) in [
        (&[Key::Right, Key::Right, Key::Right][..], 30),
        (&[Key::Left, Key::Right, Key::Left, Key::Left], 100),
        (&[Key::Right, Key::Left], 60),
        (&[Key::End, Key::Home, Key::Right], 180),
        (&[Key::Home], 0),
    ] {
        for &k in keys {
            r.key(k, Mods::NONE);
            step(&mut r, pause);
        }
        step(&mut r, 800);
        let here = r.a().here as i32;
        let (from, to) = (r.seconds(here * SECTION), r.seconds((here + 1) * SECTION));
        let at = r.ed.transport.at();
        assert!(r.a().jump.is_none() && (from..to).contains(&at), "after {keys:?} section {here} is at {at}");
        // The sound is there too, not only the picture.
        let heard = r.cx.audio.clock().at(djc_platform::host_time());
        assert!((heard - at).abs() < 0.15, "after {keys:?}: heard {heard}, shown {at}");
        let off = (phase(&r) - steady + BEAT / 2.0).rem_euclid(BEAT) - BEAT / 2.0;
        assert!(off.abs() < 0.008, "after {keys:?} the beat is {off} s off");
    }
    assert_eq!(fader_at(&r.a().mix().unwrap().auto, 0), djc_core::FaderPos::Center);
}

#[test]
fn samples_are_heard_with_the_taps_of_a_freestyle_only() {
    let mut r = Rig::still("freestyle");
    let page = r.a().choices.iter().position(|&m| m == Move::Free).expect("it is offered") / 8;
    (0..page).for_each(|_| r.press_key('m'));
    let slot = r.a().page().iter().position(|&m| m == Move::Free).unwrap();
    let key = char::from(b'1' + slot as u8);
    r.press_key(key);
    r.press_key(key);
    for (d, sheet) in &r.project().charts {
        let zones = sheet.chart.notes.iter().filter(|n| n.kind.is_free()).count();
        assert_eq!(zones, 1, "{}", d.name());
    }
    assert!(r.project().problems().iter().all(|p| !p.text.contains("freestyle")));
}

/// Plays with a real clock, and compares the taps of the bot in a freestyle with the drums.
#[test]
fn the_bot_taps_a_freestyle_in_time() {
    let mut r = Rig::helped("taps", 2);
    r.press_key('a');
    (0..4).for_each(|_| r.frame());
    let slot = r.a().choices.iter().position(|&m| m == Move::Free).unwrap();
    (0..slot / 8).for_each(|_| r.press_key('m'));
    r.press_key(char::from(b'1' + (slot % 8) as u8));
    (0..4).for_each(|_| r.frame());
    // The zone is the third bar.
    let bar = 4.0 * BEAT;
    r.ed.transport.seek(&mut r.cx, 1.5 * bar);
    r.cx.audio.record();
    let begin = std::time::Instant::now();
    while begin.elapsed().as_secs_f64() < 1.7 * bar {
        std::thread::sleep(Duration::from_millis(5));
        r.cx.audio.update();
        r.frame();
    }
    let sound = r.cx.audio.recorded();
    // Strength of a tone in every 2 ms.
    let strength = |hz: f64| -> Vec<f64> {
        let part = |i: usize| {
            let turn = |k: usize| ((i + k) as f64 * hz / 48e3 * TAU).sin_cos();
            let sum = (0..480).filter_map(|k| Some((sound.get(i + k)?[0] as f64, turn(k))));
            let (s, c) = sum.fold((0.0, 0.0), |a, (v, t)| (a.0 + v * t.0, a.1 + v * t.1));
            s.hypot(c)
        };
        (0..sound.len()).step_by(96).map(part).collect()
    };
    // Where something expected fits best, in seconds from the start of the recording.
    let place = |heard: &[f64], model: &dyn Fn(f64) -> f64| {
        let fit = |lag: f64| heard.iter().enumerate().map(|(i, v)| v * model(i as f64 * 0.002 - lag)).sum::<f64>();
        (0..(1.0 * bar / 0.002) as i32).map(|k| k as f64 * 0.002).max_by(|&a, &b| fit(a).total_cmp(&fit(b))).unwrap()
    };
    let word = [0.0, 0.75, 1.5, 2.0, 2.75, 3.5, 4.0];
    let taps = |t: f64| {
        let beat = t / BEAT;
        let Some(w) = word.windows(2).find(|w| (w[0]..w[1]).contains(&beat)) else { return -0.6 };
        // The voice has a new beginning in every half beat.
        (-((beat - w[0]) * 2.0).fract() * 1.4).exp() - 0.5
    };
    let zone = place(&strength(620.0), &taps);
    // Of either song.
    let drums: Vec<f64> = strength(90.0).iter().zip(strength(90.0 * 1.37)).map(|(a, b)| a + b).collect();
    let beat = place(&drums, &|t| (-(t.rem_euclid(BEAT)) * 14.0).exp() - 0.3);
    let off = (zone - beat + BEAT / 2.0).rem_euclid(BEAT) - BEAT / 2.0;
    assert!(off.abs() < 0.008, "{off} s off the beat");
}
