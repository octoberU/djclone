//! The mix tab driven by mouse and keys, with two click tracks at 100 and 125 BPM.

use super::*;
use crate::app::Screen;
use crate::screens::editor::Tab;
use crate::screens::editor::tests::Rig;
use crate::screens::{Mode, Play};
use djc_audio::Clip as Audio;
use djc_core::{FaderPos, TempoMap};
use djc_core::{Lane, Note, NoteKind};
use djc_edit::{Document, NewSong, NewSource, Timed};
use djc_ui::Vec2;
use std::path::Path;
use std::sync::Arc;

/// First click of song B, seconds.
const LATE: f64 = 0.8;

/// 40 s with a click on every beat.
fn clicks(path: &Path, bpm: f64, first: f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..48_000 * 40 {
        let t = i as f64 / 48_000.0 - first;
        let since = t.rem_euclid(60.0 / bpm);
        let v =
            if t < 0.0 { 0.0 } else { (since * 1500.0 * std::f64::consts::TAU).sin() * (-since * 150.0).exp() * 0.6 };
        w.write_sample((v * 32767.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

impl Rig {
    fn mixed(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("djclone-mix-{}-{name}", std::process::id()));
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let sources = [("a", 100.0, 0.5), ("b", 125.0, LATE)].map(|(name, bpm, first)| {
            let audio = root.join(format!("{name}.wav"));
            clicks(&audio, bpm, first);
            NewSource {
                audio,
                title: name.into(),
                artist: name.into(),
                tempo: TempoMap::constant(bpm, first),
                length: 40.0,
                timed: Timed::Hand,
                unsure: vec![],
            }
        });
        let doc =
            Document::create(&root.join("songs"), NewSong { sources: sources.into(), charter: String::new() }).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let ed = Editor::new(&mut cx, doc).at(&mut cx, Tab::Mix, 0.0);
        let mut rig = Self { cx, ed, c: Canvas::new(vec2(1920.0, 1200.0)), root };
        rig.frame();
        rig
    }

    fn mix(&self) -> &Mix {
        self.ed.doc.project().mix.as_ref().unwrap()
    }
    /// `down` is measured from the top of the row.
    fn on_row(&self, row: usize, tick: Tick, down: f32) -> Vec2 {
        let view = self.ed.view(&self.c);
        vec2(view.x(tick as f64), self.ed.places(self.mix(), &view)[row].lane.y + down)
    }
    fn on_fader(&self, tick: Tick, pos: FaderPos) -> Vec2 {
        let view = self.ed.view(&self.c);
        vec2(view.x(tick as f64), view.lanes.y + (pos as usize as f32 + 0.5) * FADER / 3.0)
    }
    fn fader(&self) -> Vec<(Tick, FaderPos)> {
        self.ed.chart().unwrap().fader.iter().map(|f| (f.tick, f.pos)).collect()
    }
    /// Start and end of the clips, in bars.
    fn bars(&self, row: usize) -> Vec<(f32, f32)> {
        let bar = |t: Tick| (t as f32 / BAR as f32 * 100.0).round() / 100.0;
        let mut all: Vec<_> = self.mix().rows[row].clips.iter().map(|c| (bar(c.at), bar(c.end()))).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }
    fn wheel(&mut self, at: Vec2, notches: f32) {
        self.go(at);
        self.cx.desk.wheel(notches);
        self.frame();
    }
    fn undo_all(&mut self) {
        for _ in 0..30 {
            self.key(Key::Char('z'), Mods::CTRL);
        }
    }
}

/// Click times in seconds.
fn attacks(a: &Audio) -> Vec<f64> {
    let mut out: Vec<f64> = vec![];
    for (i, f) in a.frames.iter().enumerate() {
        let t = i as f64 / a.rate as f64;
        if f[0].abs() > 0.1 && out.last().is_none_or(|l| t - l > 0.1) {
            out.push(t);
        }
    }
    out
}

#[test]
fn a_new_mix_is_matched_and_explains_itself_when_asked() {
    let mut r = Rig::mixed("first");
    assert_eq!(r.mix().bpm, 125.0, "the slower song is sped up");
    assert!(r.ed.transport.music.is_some(), "it can be heard");
    assert!(!r.ed.guide_open(), "it never opens by itself");
    r.ed.mix.guide = true;
    r.frame();
    // "Swap every 8 bars", the first and largest preset.
    r.click(vec2(1160.0, 790.0));
    assert_eq!(r.fader().iter().map(|f| f.0 / BAR).collect::<Vec<_>>(), [0, 8, 16], "{:?}", r.fader());
    assert!(!r.ed.guide_open(), "out of the way once something was done");
    r.key(Key::Char('z'), Mods::CTRL);
    assert!(r.fader().is_empty() && !r.ed.guide_open());
}

#[test]
fn clips_move_trim_and_loop() {
    let mut r = Rig::mixed("clips");
    r.ed.mix.guide = false;
    // Song A has half a second before its first bar.
    let (start, end) = r.bars(0)[0];
    assert_eq!(start, -0.21);
    // Clips snap to beats wherever they were grabbed.
    r.drag(r.on_row(0, 5 * BAR + 100, 50.0), r.on_row(0, 7 * BAR + 160, 50.0));
    assert_eq!(r.bars(0), [(1.79, end + 2.0)]);
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(r.bars(0), [(start, end)], "one step back");

    let right = r.mix().rows[0].clips[0].end();
    r.drag(r.on_row(0, right, 50.0) - vec2(4.0, 0.0), r.on_row(0, 8 * BAR, 50.0));
    assert_eq!(r.bars(0), [(start, 8.0)]);
    let left = r.mix().rows[0].clips[0].at;
    r.drag(r.on_row(0, left, 50.0) + vec2(4.0, 0.0), r.on_row(0, 4 * BAR, 50.0));
    assert_eq!(r.bars(0), [(4.0, 8.0)]);
    assert_eq!(r.mix().rows[0].clips[0].from, 4 * BAR, "what is left stays where it was");
    // By the corner in the title.
    r.drag(r.on_row(0, 8 * BAR, 12.0) - vec2(5.0, 0.0), r.on_row(0, 14 * BAR, 12.0));
    assert_eq!((r.bars(0), r.mix().rows[0].clips[0].repeat), (vec![(4.0, 14.0)], Some(4 * BAR)));
    // Song B is unchanged.
    assert_eq!(r.bars(1)[0].0, -0.42);
}

#[test]
fn clips_are_cut_copied_and_deleted() {
    let mut r = Rig::mixed("cut");
    r.ed.mix.guide = false;
    let (start, end) = r.bars(0)[0];
    r.key(Key::Char('2'), Mods::NONE);
    r.click(r.on_row(0, 4 * BAR + 30, 50.0));
    r.click(r.on_row(0, 8 * BAR - 30, 50.0));
    assert_eq!(r.bars(0), [(start, 4.0), (4.0, 8.0), (8.0, end)]);
    r.key(Key::Char('1'), Mods::NONE);
    // Mute, reverse, then delete the middle.
    r.click(r.on_row(0, 6 * BAR, 50.0));
    r.key(Key::Char('m'), Mods::NONE);
    r.key(Key::Char('r'), Mods::NONE);
    let clip = r.mix().clip(r.ed.mix.selection[0]).unwrap().clone();
    assert!(clip.mute && clip.reverse && clip.at == 4 * BAR);
    r.key(Key::Char('c'), Mods::CTRL);
    r.key(Key::Delete, Mods::NONE);
    assert_eq!(r.bars(0), [(start, 4.0), (8.0, end)]);
    r.right_click(r.on_row(0, 9 * BAR, 50.0));
    assert_eq!(r.bars(0), [(start, 4.0)]);
    // Pasted at the playhead. A click on the ruler puts it at bar 11.
    r.click(vec2(r.on_row(0, 10 * BAR, 0.0).x, RULER.y + 14.0));
    r.key(Key::Char('v'), Mods::CTRL);
    assert_eq!(r.bars(0), [(start, 4.0), (10.0, 14.0)]);
    r.key(Key::Char('d'), Mods::CTRL);
    assert_eq!(r.bars(0), [(start, 4.0), (10.0, 14.0), (14.0, 18.0)]);
    r.undo_all();
    assert_eq!(r.bars(0), [(start, end)]);
}

#[test]
fn a_box_selects_and_fades_apply_to_all_of_it() {
    let mut r = Rig::mixed("box");
    r.ed.mix.guide = false;
    // Box from the empty samples row up across both songs.
    r.drag(r.on_row(2, 3 * BAR, 40.0), r.on_row(0, 5 * BAR, 40.0));
    assert_eq!(r.ed.mix.selection.len(), 2);
    let handle = r.on_row(0, r.mix().rows[0].clips[0].at, 3.0 + clips::TITLE + 7.0) + vec2(16.0, 0.0);
    r.drag(handle, r.on_row(0, 2 * BAR, 30.0));
    assert!(r.mix().clips().all(|c| c.fade_in == 2 * BAR - r.mix().rows[0].clips[0].at));
}

#[test]
fn the_crossfader_lane() {
    use FaderPos::*;
    let mut r = Rig::mixed("fader");
    r.ed.mix.guide = false;
    r.click(r.on_fader(0, Left) + vec2(9.0, 0.0));
    let first = r.fader()[0].0;
    r.click(r.on_fader(8 * BAR, Right));
    assert_eq!(r.fader(), [(first, Left), (8 * BAR, Right)]);
    // Held for two bars, then back.
    r.drag(r.on_fader(12 * BAR, Center), r.on_fader(14 * BAR, Center));
    assert_eq!(r.fader(), [(first, Left), (8 * BAR, Right), (12 * BAR, Center), (14 * BAR, Right)]);
    r.drag(r.on_fader(8 * BAR, Right), r.on_fader(10 * BAR, Right));
    assert_eq!(r.fader()[1], (10 * BAR, Right));
    r.right_click(r.on_fader(12 * BAR, Center));
    assert_eq!(r.fader(), [(first, Left), (10 * BAR, Right)], "a move that changes nothing goes too");
    // Automatic moves are part of the sound, not of the chart.
    r.click(vec2(168.0, 322.0));
    assert!(r.ed.mix.automatic);
    r.click(r.on_fader(4 * BAR, Right));
    assert_eq!((r.mix().auto.len(), r.fader().len()), (1, 2));
}

#[test]
fn mute_solo_volume_and_lanes() {
    let mut r = Rig::mixed("rows");
    r.ed.mix.guide = false;
    let y = |row: usize| 350.0 + row as f32 * ROW;
    let heard = |r: &Rig| r.mix().rows.iter().map(|w| r.mix().heard(w)).collect::<Vec<_>>();
    r.click(vec2(297.0, y(0) + 20.0));
    assert_eq!(heard(&r), [false, true, true]);
    r.click(vec2(297.0, y(0) + 20.0));
    r.click(vec2(333.0, y(1) + 20.0));
    assert_eq!(heard(&r), [false, true, false], "solo leaves only that one");
    r.click(vec2(333.0, y(1) + 20.0));
    // Volume to maximum, then reset with a double click.
    r.drag(vec2(96.0, y(0) + 58.0), vec2(300.0, y(0) + 58.0));
    assert_eq!(r.mix().rows[0].gain, 2.0);
    r.click(vec2(120.0, y(0) + 58.0));
    r.click(vec2(120.0, y(0) + 58.0));
    assert_eq!(r.mix().rows[0].gain, 1.0);
    r.click(vec2(242.0, y(0) + 58.0));
    assert_eq!(r.mix().rows[0].lane, djc_edit::mix::Route::Backing);
    // Volume curve: click adds a point, right click removes it.
    r.click(vec2(280.0, y(0) + 58.0));
    let place = r.on_row(0, 4 * BAR, ROW + CURVE - 10.0);
    r.click(place);
    let curve = &r.mix().rows[0].volume.0;
    assert_eq!((curve.len(), curve[0].at), (1, 4 * BAR));
    assert!(curve[0].value < 0.1);
    r.right_click(place);
    assert!(r.mix().rows[0].volume.is_empty());
}

#[test]
fn the_beat_window_shifts_a_song() {
    let mut r = Rig::mixed("beat");
    r.ed.mix.guide = false;
    // Song B is actually half a second later.
    r.ed.doc.edit("Wrong", |p| p.set_timing(1, TempoMap::constant(125.0, LATE - 0.5), Timed::Hand));
    r.click(vec2(1160.0, 196.0));
    assert!(r.ed.mix.busy(), "BEAT opens it");
    r.drag(vec2(900.0, 500.0), vec2(900.0 + 0.5 * 220.0, 500.0));
    let offset = r.ed.doc.project().sources[1].tempo.offset;
    assert!((offset - LATE).abs() < 1e-3, "{offset}");
    r.key(Key::Space, Mods::NONE);
    assert!(!r.ed.transport.playing(), "the mix stays quiet");
    r.key(Key::Escape, Mods::NONE);
    assert!(!r.ed.mix.busy());
    assert!(r.ed.asking.is_none(), "Esc closes the window, not the song");
}

/// From saving to playing: the game gets the beats of both songs on one grid.
#[test]
fn saving_writes_both_songs_in_time() {
    let mut r = Rig::mixed("save");
    r.click(vec2(1160.0, 790.0));
    // A song without notes is not published.
    let note = djc_core::Note { tick: 0, lane: djc_core::Lane::Green, kind: djc_core::NoteKind::Tap };
    r.ed.doc.edit("Add a note", |p| {
        std::sync::Arc::make_mut(&mut p.charts.values_mut().next().unwrap().chart).notes.push(note)
    });
    r.key(Key::Char('s'), Mods::CTRL);
    r.frame();
    let song = djc_song::Song::open(r.ed.doc.dir()).unwrap();
    assert_eq!(song.file.tempo.changes[0].bpm, 125.0);
    for (name, count) in [("green.wav", 80), ("blue.wav", 80)] {
        let sound = Audio::load(&r.ed.doc.dir().join(name)).unwrap();
        let found = attacks(&sound);
        assert!(found.len() > count - 20, "{name}: {} clicks", found.len());
        for t in found {
            let beat = song.file.tempo.beat(t);
            assert!((beat - beat.round()).abs() * 0.48 < 0.006, "{name} at {t}: beat {beat}");
        }
    }
    let mut play = Play::new(&mut r.cx, &song, djc_core::Difficulty::Expert, Mode::Demo).unwrap();
    let limit = djc_platform::host_time() + 20.0;
    while r.cx.audio.clock().at(djc_platform::host_time()) < 1.0 && djc_platform::host_time() < limit {
        std::thread::sleep(std::time::Duration::from_millis(5));
        r.cx.audio.update();
        play.update(&mut r.cx, 0.005);
    }
    assert!(r.cx.audio.clock().running(), "it plays");
}

#[test]
fn a_dropped_sound_joins_the_samples() {
    let mut r = Rig::mixed("sample");
    r.ed.mix.guide = false;
    let file = r.root.join("Air Horn!.wav");
    clicks(&file, 60.0, 0.0);
    r.click(vec2(r.on_row(0, 4 * BAR, 0.0).x, RULER.y + 14.0));
    r.cx.desk.drop_file(file);
    let limit = djc_platform::host_time() + 20.0;
    while r.mix().samples.is_empty() && djc_platform::host_time() < limit {
        std::thread::sleep(std::time::Duration::from_millis(5));
        r.frame();
    }
    r.frame();
    assert_eq!((r.bars(2)[0].0, r.mix().samples[0].file.as_str()), (4.0, "sources/air-horn-.wav"));
    assert_eq!(r.ed.state_of(Sound::Sample(0)), djc_mix::State::Ready);
    r.key(Key::Char('z'), Mods::CTRL);
    assert!(r.mix().rows[2].clips.is_empty());
}

#[test]
fn the_start_and_end_of_the_song() {
    use djc_core::{Lane, Note, NoteKind};
    let mut r = Rig::mixed("ends");
    r.ed.mix.guide = false;
    let (first, last) = r.mix().ends();
    // The flags are inside the ends.
    let flag = |r: &Rig, tick: Tick, side: f32| vec2(r.on_row(0, tick, 0.0).x + side, RULER.y + 14.0);
    r.drag(flag(&r, first, 20.0), flag(&r, 4 * BAR + 300, 0.0));
    r.drag(flag(&r, last, -20.0), flag(&r, 12 * BAR - 200, 0.0));
    assert_eq!(r.mix().ends(), (4 * BAR, 12 * BAR), "on bar lines");
    let bar = 4.0 * 60.0 / 125.0;
    assert!((r.ed.transport.length - 8.0 * bar).abs() < 1e-6);
    assert_eq!(r.ed.transport.at(), 0.0, "the playhead cannot be outside");
    // One undo step each. Right click resets.
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(r.mix().ends(), (4 * BAR, last));
    r.right_click(flag(&r, 4 * BAR, 20.0));
    assert_eq!((r.mix().ends(), r.mix().start), ((first, last), None));
    // Esc cancels.
    r.press(flag(&r, first, 20.0));
    r.go(flag(&r, 6 * BAR, 0.0));
    assert_eq!(r.mix().ends().0, 6 * BAR);
    r.key(Key::Escape, Mods::NONE);
    r.release();
    assert_eq!((r.mix().start, r.ed.asking.is_none()), (None, true));
    // With the keys, at the playhead.
    r.click(flag(&r, 2 * BAR, 0.0));
    r.key(Key::Char('i'), Mods::NONE);
    r.click(flag(&r, 10 * BAR, 0.0));
    r.key(Key::Char('o'), Mods::NONE);
    assert_eq!(r.mix().ends(), (2 * BAR, 10 * BAR));
    r.click(flag(&r, 2 * BAR + 480, 0.0));
    r.key(Key::Char('o'), Mods::NONE);
    assert_eq!(r.mix().ends(), (2 * BAR, 10 * BAR), "less than a bar is refused");

    // Notes stay with their music. Those outside only stay in the project.
    let note = |tick| Note { tick, lane: Lane::Green, kind: NoteKind::Tap };
    if r.ed.chart().is_none() {
        r.ed.doc.edit("Chart", |p| {
            _ = p.charts.insert(djc_core::Difficulty::Expert, djc_edit::Sheet { level: 5, chart: Default::default() })
        });
    }
    r.ed.doc.edit("Add notes", |p| {
        std::sync::Arc::make_mut(&mut p.charts.values_mut().next().unwrap().chart).notes.extend([
            note(0),
            note(2 * BAR),
            note(9 * BAR),
            note(11 * BAR),
        ])
    });
    r.frame();
    r.key(Key::Char('s'), Mods::CTRL);
    r.frame();
    assert!(!r.ed.doc.dirty());
    let song = djc_song::Song::open(r.ed.doc.dir()).unwrap();
    let chart = song.compiled(djc_core::Difficulty::Expert).unwrap().0;
    let times: Vec<f64> = chart.notes.iter().map(|n| n.start).collect();
    assert!(times.len() == 2 && times[0].abs() < 1e-9 && (times[1] - 7.0 * bar).abs() < 1e-9, "{times:?}");
    assert!((song.file.length - 8.0 * bar).abs() < 1e-6);
    // The saved audio is just that part, with a click on every beat of the grid.
    let sound = Audio::load(&r.ed.doc.dir().join("green.wav")).unwrap();
    assert!((sound.seconds() - 8.0 * bar).abs() < 0.001);
    let found = attacks(&sound);
    assert!((30..=33).contains(&found.len()), "{} clicks", found.len());
    for t in found.iter().skip(1) {
        let beat = song.file.tempo.beat(*t);
        assert!((beat - beat.round()).abs() * 0.48 < 0.006, "{t}: beat {beat}");
    }
    let again = Document::open(r.ed.doc.dir()).unwrap();
    assert_eq!(again.project(), r.ed.doc.project());
    assert_eq!(again.project().charts.values().next().unwrap().chart.notes.len(), 4);
    // View shows what the game gets, Compose everything.
    r.ed.tab = Tab::View;
    r.frame();
    assert_eq!(r.ed.auto.as_ref().unwrap().1.chart().notes.len(), 2);
    r.ed.tab = Tab::Compose;
    r.frame();
    assert_eq!(r.ed.auto.as_ref().unwrap().1.chart().notes.len(), 4);
}

#[test]
fn an_unplayable_save_leaves_the_published_song_alone() {
    let mut r = Rig::mixed("blocked");
    let tap = |tick| Note { tick, lane: Lane::Red, kind: NoteKind::Tap };
    let set = |r: &mut Rig, notes: Vec<Note>, bpm: f64| {
        r.ed.doc.edit("Change", |p| {
            let sheet = p.charts.values_mut().next().unwrap();
            Arc::make_mut(&mut sheet.chart).notes = notes;
            p.mix.as_mut().unwrap().bpm = bpm;
        });
        r.frame();
    };
    let green = r.ed.doc.dir().join("green.wav");
    set(&mut r, vec![tap(480), tap(960)], 125.0);
    r.ed.save(&mut r.cx, None);
    r.frame();
    assert!(!r.ed.doc.dirty());
    let before = std::fs::read(&green).unwrap();

    // Two notes in the same place, and another tempo.
    set(&mut r, vec![tap(480), tap(480)], 100.0);
    r.ed.save(&mut r.cx, None);
    r.frame();
    assert!(!r.ed.doc.dirty(), "the project is saved");
    assert!(std::fs::read(&green).unwrap() == before, "the old charts still have their sound");

    set(&mut r, vec![tap(480)], 100.0);
    r.ed.save(&mut r.cx, None);
    r.frame();
    assert!(std::fs::read(&green).unwrap() != before);
}

#[test]
fn vocals_can_be_moved_into_the_other_songs_key() {
    use djc_edit::{Vocals, mix::Part};
    let mut r = Rig::mixed("vocal-key");
    r.ed.doc.edit("Split", |p| p.split(0));
    r.frame();
    let row = r.mix().rows.iter().position(|r| r.of.is_some_and(|v| v.part == Part::Vocals)).unwrap();
    let button = r.on_row(row, 0, 21.0);
    let button = vec2(r.ed.view(&r.c).lanes.x - 124.0, button.y);
    let vocals = |r: &Rig| r.ed.doc.project().sources[0].vocals;
    let shift = |r: &Rig| r.ed.doc.project().vocal_shift(0);

    r.click(button);
    r.frame();
    assert_eq!(vocals(&r), Vocals::Match);
    let fit = shift(&r).expect("both keys are found");
    assert!(fit.abs() <= 3);
    assert_eq!(r.ed.doc.can_undo(), Some("Match the key of the vocals"), "finding them is not a step of its own");

    r.wheel(button, 1.0);
    r.wheel(button, 1.0);
    assert_eq!((vocals(&r), shift(&r)), (Vocals::By(fit + 2), Some(fit + 2)));
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(vocals(&r), Vocals::Match);
    r.click(button);
    assert_eq!((vocals(&r), shift(&r)), (Vocals::Own, Some(0)));

    let top = r.ed.mix.top;
    r.wheel(button, 1.0);
    assert_eq!((vocals(&r), top), (Vocals::Own, r.ed.mix.top), "the wheel only turns it while it is on");
    // Before it was known: it is filled in again without losing the redo.
    r.undo_all();
    r.key(Key::Char('y'), Mods::CTRL);
    r.key(Key::Char('y'), Mods::CTRL);
    r.frame();
    assert_eq!((vocals(&r), shift(&r)), (Vocals::Match, Some(fit)));
    assert!(r.ed.doc.can_redo().is_some());
}
