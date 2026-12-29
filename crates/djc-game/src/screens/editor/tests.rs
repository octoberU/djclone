//! Compose driven by mouse and keys, on the sampler song (120 BPM).

use super::strip::Strip;
use super::tools::{Kind, Row};
use super::*;
use djc_core::{Effect, EffectZone, FaderPos, Lane, Note, NoteKind, PPQ, ScratchDir, Tick};
use djc_edit::notes::{Item, Phrase};
use djc_ui::{MouseButton, Press, Vec2};
use std::path::PathBuf;

pub struct Rig {
    pub cx: Cx,
    pub ed: Editor,
    pub c: Canvas,
    pub root: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Start of the empty part of the chart, in beats. From beat 36 on there is a tap on every beat.
const FREE: Tick = 34;

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("djclone-tools-{}-{name}", std::process::id()));
        let song = crate::capture::sampler_song(&root.join("songs")).unwrap();
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let ed = Editor::new(&mut cx, Document::open(&song.dir).unwrap()).at(&mut cx, Tab::Compose, FREE as f64 / 2.0);
        let mut rig = Self { cx, ed, c: Canvas::new(vec2(1920.0, 1200.0)), root };
        rig.ed.doc.edit("Clear", |p| p.charts.get_mut(&Difficulty::Hard).unwrap().chart = Arc::default());
        rig.frame();
        rig
    }

    pub fn frame(&mut self) {
        self.ed.update(&mut self.cx, 0.01);
        self.c.reset(vec2(1920.0, 1200.0));
        self.cx.desk.begin_frame();
        self.ed.draw(&mut self.cx, &mut self.c);
        self.cx.desk.end_frame(0.01);
    }
    pub fn press(&mut self, at: Vec2) {
        self.cx.desk.moved(at);
        self.cx.desk.button(MouseButton::Left, true);
        self.frame();
    }
    pub fn go(&mut self, at: Vec2) {
        self.cx.desk.moved(at);
        self.frame();
    }
    pub fn release(&mut self) {
        self.cx.desk.button(MouseButton::Left, false);
        self.frame();
        self.frame();
    }
    pub fn click(&mut self, at: Vec2) {
        self.press(at);
        self.release();
    }
    pub fn drag(&mut self, from: Vec2, to: Vec2) {
        self.press(from);
        self.go(to);
        self.release();
    }
    pub fn right_click(&mut self, at: Vec2) {
        self.cx.desk.moved(at);
        self.cx.desk.button(MouseButton::Right, true);
        self.cx.desk.button(MouseButton::Right, false);
        self.frame();
        self.frame();
    }
    pub fn key(&mut self, key: Key, mods: Mods) {
        self.cx.desk.mods = mods;
        self.cx.desk.key(Press { key, mods, repeat: false });
        self.frame();
        self.cx.desk.mods = Mods::NONE;
        self.frame();
    }
    fn tool(&mut self, digit: char) {
        self.key(Key::Char(digit), Mods::NONE);
    }

    /// Strip position, in ticks from the playhead.
    fn flat(&self, ticks: Tick, row: Row) -> Vec2 {
        Strip::point(&self.ed.strip(&self.ed.tempo()), FREE * PPQ + ticks, row)
    }
    /// Highway position.
    fn far(&self, ticks: Tick, lane: Lane) -> Vec2 {
        let time = self.ed.tempo().seconds(FREE * PPQ + ticks);
        compose::from_highway(
            self.ed.auto.as_ref().unwrap().1.highway().place(lane, time, self.ed.transport.at()).unwrap(),
        )
    }

    fn notes(&self) -> Vec<(Tick, Lane, NoteKind)> {
        self.ed.chart().unwrap().notes.iter().map(|n: &Note| (n.tick - FREE * PPQ, n.lane, n.kind)).collect()
    }
    fn fades(&self) -> Vec<(Tick, FaderPos)> {
        self.ed.chart().unwrap().fader.iter().map(|f| (f.tick - FREE * PPQ, f.pos)).collect()
    }
    fn spikes(&self) -> Vec<(Tick, FaderPos)> {
        self.ed.chart().unwrap().spikes.iter().map(|f| (f.tick - FREE * PPQ, f.pos)).collect()
    }
}

use Lane::*;
use NoteKind::*;

#[test]
fn taps_on_the_highway_and_the_strip() {
    let mut r = Rig::new("tap");
    r.tool('2');
    assert_eq!(r.ed.compose.kind, Kind::Tap);
    r.click(r.far(480, Green) + vec2(4.0, 3.0));
    r.click(r.far(240, Red));
    r.click(r.flat(480, Row::Blue) + vec2(5.0, -4.0));
    assert_eq!(r.notes(), [(240, Red, Tap), (480, Green, Tap), (480, Blue, Tap)]);
    // A second note in the same place is refused and adds no undo step.
    r.click(r.far(480, Green));
    assert_eq!(r.notes().len(), 3);
    for left in [2, 1, 0] {
        r.key(Key::Char('z'), Mods::CTRL);
        assert_eq!(r.notes().len(), left);
    }
    (0..3).for_each(|_| r.key(Key::Char('y'), Mods::CTRL));
    assert_eq!(r.notes().len(), 3);
    r.right_click(r.far(480, Green));
    r.right_click(r.flat(240, Row::Red));
    assert_eq!(r.notes(), [(480, Blue, Tap)]);
}

#[test]
fn dragging_a_tap_fills_the_lane_in_one_step() {
    let mut r = Rig::new("fill");
    r.tool('2');
    r.click(r.flat(240, Row::Red));
    r.drag(r.flat(0, Row::Red), r.flat(600, Row::Red));
    assert_eq!(r.notes().iter().map(|n| n.0).collect::<Vec<_>>(), [0, 120, 240, 360, 480, 600]);
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(r.notes().len(), 1);
    // Backwards, cancelled with Esc.
    r.press(r.flat(960, Row::Green));
    r.go(r.flat(480, Row::Green));
    r.key(Key::Escape, Mods::NONE);
    r.release();
    assert_eq!(r.notes().len(), 1);
    // Without snapping.
    r.cx.desk.mods = Mods::SHIFT;
    r.click(r.flat(1000, Row::Green));
    let tick = r.notes()[1].0;
    assert!((998..=1002).contains(&tick), "{tick}");
}

#[test]
fn long_notes_follow_the_drag() {
    let mut r = Rig::new("long");
    r.tool('3');
    r.drag(r.flat(960, Row::Green), r.flat(0, Row::Green));
    r.drag(r.far(120, Blue), r.far(600, Blue));
    r.tool('5');
    r.drag(r.flat(1200, Row::Blue), r.flat(1680, Row::Blue));
    assert_eq!(
        r.notes(),
        [(0, Green, Hold { len: 960 }), (120, Blue, Hold { len: 480 }), (1200, Blue, FreeScratch { len: 480 })]
    );
}

#[test]
fn scratches_keep_to_the_outer_lanes() {
    let mut r = Rig::new("scratch");
    r.tool('4');
    r.click(r.far(240, Red));
    r.click(r.flat(240, Row::Red));
    assert_eq!(r.notes(), [], "red has no record");
    let stroke = |len, step, dir| Scratch { len, step, dir };
    r.click(r.flat(0, Row::Green));
    r.key(Key::Char('x'), Mods::NONE);
    // Wheel during a drag: closer strokes.
    r.press(r.flat(960, Row::Blue));
    r.go(r.flat(1440, Row::Blue));
    r.cx.desk.wheel(2.0);
    r.frame();
    r.release();
    assert_eq!(
        r.notes(),
        [(0, Green, stroke(240, 240, ScratchDir::Any)), (960, Blue, stroke(600, 120, ScratchDir::Up))]
    );
    // One hand scratches, so only red taps are allowed.
    r.tool('2');
    r.click(r.flat(1080, Row::Green));
    assert_eq!(r.notes().len(), 2);
    r.click(r.flat(1080, Row::Red));
    assert_eq!(r.notes().len(), 3);
    r.tool('3');
    r.drag(r.flat(1200, Row::Red), r.flat(1440, Row::Red));
    assert_eq!(r.notes().len(), 3);
}

#[test]
fn the_crossfader_moves_spikes_and_silences() {
    let mut r = Rig::new("fader");
    r.tool('6');
    r.click(r.far(0, Green));
    r.drag(r.flat(480, Row::Blue), r.flat(720, Row::Blue));
    use FaderPos::*;
    assert_eq!(r.fades(), [(0, Left), (480, Right), (720, Left)]);
    r.click(r.flat(1440, Row::Red));
    assert_eq!(r.fades()[3], (1440, Center));
    r.tool('2');
    r.click(r.flat(240, Row::Blue));
    assert_eq!(r.notes(), [], "blue cannot be heard here");
    r.click(r.flat(1440, Row::Blue));
    assert_eq!(r.notes().len(), 1);
    r.tool('6');
    r.right_click(r.flat(480, Row::Fader));
    assert_eq!(r.fades(), [(0, Left), (1440, Center)], "what is then the same twice goes too");
}

#[test]
fn quick_crossfades_are_placed_moved_and_deleted() {
    let mut r = Rig::new("spike");
    r.tool('7');
    r.click(r.flat(240, Row::Blue));
    // A drag puts one on every line of the beat snap.
    r.drag(r.flat(960, Row::Green), r.flat(1440, Row::Green));
    use FaderPos::*;
    assert_eq!(r.spikes(), [(240, Right), (960, Left), (1080, Left), (1200, Left), (1320, Left), (1440, Left)]);
    r.click(r.flat(480, Row::Red));
    assert_eq!(r.spikes().len(), 6, "the crossfader is in the middle already");
    for tick in [1080, 1200, 1320] {
        r.right_click(r.flat(tick, Row::Fader));
    }
    r.tool('1');
    r.drag(r.flat(240, Row::Fader), r.flat(480, Row::Fader));
    assert_eq!(r.spikes(), [(480, Right), (960, Left), (1440, Left)]);
    r.ed.chart().unwrap().check().unwrap();
}

#[test]
fn phrases_cover_bars_and_whole_notes() {
    let mut r = Rig::new("phrase");
    r.tool('3');
    // Beat 34 is the third of its bar, so the bar ends at 960.
    r.drag(r.flat(720, Row::Green), r.flat(1200, Row::Green));
    r.tool('8');
    r.click(r.flat(0, Row::Euphoria));
    let chart = r.ed.chart().unwrap();
    assert_eq!(chart.euphoria, [djc_core::Span { tick: 32 * PPQ, len: 4 * PPQ + 240 }]);
    r.tool('9');
    r.drag(r.flat(0, Row::Effects), r.flat(2000, Row::Effects));
    let span = djc_core::Span { tick: 32 * PPQ, len: 8 * PPQ };
    assert_eq!(r.ed.chart().unwrap().effects[..1], [EffectZone { span, ..Default::default() }]);
    // Changing the effect and lane of the selected zone also changes the default.
    r.ed.compose.selection = vec![Item::Phrase(Phrase::Effects, span.tick)];
    r.ed.set_zone(true, Some(Effect::Delay), Some(Some(Lane::Blue)));
    assert_eq!(
        r.ed.chart().unwrap().effects[..1],
        [EffectZone { span, lane: Some(Lane::Blue), effect: Effect::Delay }]
    );
    assert_eq!(r.ed.compose.options.effect, Effect::Delay);
    r.right_click(r.flat(0, Row::Effects));
    assert!(r.ed.chart().unwrap().effects.is_empty());
    // Shorten with Select.
    r.tool('1');
    r.drag(r.flat(1200, Row::Euphoria), r.flat(1920, Row::Euphoria));
    assert_eq!(r.ed.chart().unwrap().euphoria[0].len, 6 * PPQ);
}

#[test]
fn selecting_moving_and_resizing() {
    let mut r = Rig::new("select");
    r.tool('2');
    r.drag(r.flat(0, Row::Green), r.flat(240, Row::Green));
    r.tool('3');
    r.drag(r.flat(480, Row::Red), r.flat(960, Row::Red));
    r.tool('1');
    r.drag(r.flat(-60, Row::Green), r.flat(300, Row::Red));
    assert_eq!(r.ed.compose.selection.len(), 3);
    // Two beats later and to blue.
    r.drag(r.flat(120, Row::Green), r.flat(1080, Row::Blue));
    assert_eq!(r.notes(), [(480, Red, Hold { len: 480 }), (960, Blue, Tap), (1080, Blue, Tap), (1200, Blue, Tap)]);
    r.key(Key::Left, Mods::NONE);
    r.key(Key::Left, Mods::NONE);
    r.key(Key::Up, Mods::NONE);
    // Red is occupied there.
    assert_eq!(r.notes()[1], (720, Blue, Tap));
    r.key(Key::Char('z'), Mods::CTRL);
    assert_eq!(r.notes()[1], (960, Blue, Tap), "nudges undo together");
    // End of the hold, on both surfaces.
    r.drag(r.flat(960, Row::Red), r.flat(720, Row::Red));
    assert_eq!(r.notes()[0], (480, Red, Hold { len: 240 }));
    r.drag(r.far(720, Red), r.far(840, Red));
    assert_eq!(r.notes()[0], (480, Red, Hold { len: 360 }));
    r.drag(r.far(480, Red), r.far(240, Green));
    assert_eq!(r.notes()[0], (240, Green, Hold { len: 360 }));
    // Ctrl toggles.
    r.click(r.flat(960, Row::Blue));
    r.cx.desk.mods = Mods::CTRL;
    r.click(r.flat(1200, Row::Blue));
    r.click(r.flat(960, Row::Blue));
    r.cx.desk.mods = Mods::NONE;
    assert_eq!(r.ed.compose.selection, [Item::Note(FREE * PPQ + 1200, Blue)]);
    r.key(Key::Delete, Mods::NONE);
    assert_eq!(r.notes().len(), 3);
    assert!(r.ed.compose.selection.is_empty());
}

#[test]
fn copies_repeat_and_mirror() {
    let mut r = Rig::new("copy");
    r.tool('2');
    r.click(r.flat(0, Row::Green));
    r.click(r.flat(240, Row::Red));
    r.key(Key::Char('a'), Mods::CTRL);
    r.key(Key::Char('d'), Mods::CTRL);
    assert_eq!(
        r.notes().iter().map(|n| (n.0, n.1)).collect::<Vec<_>>(),
        [(0, Green), (240, Red), (480, Green), (720, Red)]
    );
    r.key(Key::Char('m'), Mods::NONE);
    assert_eq!(r.notes()[2..], [(480, Blue, Tap), (720, Red, Tap)]);
    r.key(Key::Char('c'), Mods::CTRL);
    r.key(Key::PageDown, Mods::NONE);
    r.key(Key::Char('v'), Mods::CTRL);
    assert_eq!(r.notes()[4..], [(1920, Blue, Tap), (2160, Red, Tap)]);
    r.key(Key::Char('v'), Mods::CTRL);
    assert_eq!(r.notes().len(), 6, "nothing fits on top of itself");
}

#[test]
fn a_freestyle_is_for_samples_on_red_and_for_the_crossfader_beside_it() {
    let mut r = Rig::new("freestyle");
    r.tool('0');
    r.drag(r.flat(0, Row::Red), r.flat(1920, Row::Red));
    assert_eq!(r.notes(), [(0, Red, Freestyle { len: 1920 })]);
    r.drag(r.flat(0, Row::Green), r.flat(960, Row::Green));
    r.drag(r.flat(1440, Row::Fader), r.flat(1920, Row::Fader));
    let zones =
        |r: &Rig| r.ed.chart().unwrap().free_fader.iter().map(|s| (s.tick - FREE * PPQ, s.len)).collect::<Vec<_>>();
    assert_eq!((zones(&r), r.notes().len()), (vec![(0, 960), (1440, 480)], 1));
    r.drag(r.flat(0, Row::Green), r.flat(480, Row::Green));
    r.drag(r.flat(240, Row::Blue), r.flat(960, Row::Blue));
    assert_eq!(r.ed.chart().unwrap().mix_green[0].len, 480);
    assert_eq!(r.ed.chart().unwrap().mix_blue[0].len, 720);
    // Not over notes, but red ones.
    r.tool('2');
    r.click(r.flat(1200, Row::Blue));
    r.click(r.flat(480, Row::Green));
    assert_eq!(r.notes().len(), 2, "no green note where the crossfader is free");
    r.tool('0');
    r.drag(r.flat(960, Row::Blue), r.flat(1440, Row::Blue));
    assert_eq!(zones(&r).len(), 2);
}

#[test]
fn everything_has_a_button() {
    let mut r = Rig::new("buttons");
    // Tools from top to bottom.
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        r.click(vec2(130.0, 115.0 + i as f32 * 46.0));
        assert_eq!(r.ed.compose.kind, kind);
    }
    r.tool('2');
    r.click(r.flat(0, Row::Green));
    let act = |i: usize| vec2(60.0 + (i % 4) as f32 * 49.0, 587.0 + (i / 4) as f32 * 49.0);
    r.click(act(0));
    assert_eq!(r.notes().len(), 0, "undo");
    r.click(act(1));
    r.click(act(2));
    assert_eq!((r.notes().len(), r.ed.compose.selection.len()), (1, 1), "redo, select all");
    r.click(act(3));
    assert_eq!(r.notes()[0].1, Blue, "mirror");
    r.click(act(6));
    assert_eq!(r.notes().len(), 2, "duplicate");
    r.click(act(7));
    assert_eq!(r.notes().len(), 1, "delete");
}

#[test]
fn difficulties_are_a_list_at_the_top() {
    let mut r = Rig::new("levels");
    r.tool('2');
    r.click(r.flat(0, Row::Green));
    let row = |i: usize| 74.0 + 10.0 + i as f32 * 62.0 + 27.0;
    let open = difficulties::BUTTON.center();
    r.click(open);
    assert!(r.ed.picking);
    // Expert as a copy of Hard. The click must not reach the highway below.
    r.click(vec2(1130.0, row(3)));
    assert_eq!((r.ed.difficulty, r.notes().len(), r.ed.picking), (Difficulty::Expert, 1, false));
    r.click(open);
    r.click(vec2(1030.0, row(0)));
    assert_eq!((r.ed.difficulty, r.notes().len()), (Difficulty::Easy, 0));
    r.click(open);
    r.click(vec2(1420.0, row(0)));
    r.click(vec2(700.0, 700.0));
    assert!(!r.ed.picking && !r.ed.doc.project().charts.contains_key(&Difficulty::Easy));
    assert_eq!((r.ed.difficulty, r.notes().len()), (Difficulty::Expert, 1), "closing the list places nothing");
    r.key(Key::Char('z'), Mods::CTRL);
    assert!(r.ed.doc.project().charts.contains_key(&Difficulty::Easy));
}

#[test]
fn a_mistake_leads_to_its_place() {
    let mut r = Rig::new("mistakes");
    r.ed.doc.edit("Old chart", |p| {
        let notes = [40, 48].map(|b| Note {
            tick: b * PPQ,
            lane: Red,
            kind: Scratch { len: 480, step: 240, dir: ScratchDir::Any },
        });
        p.charts.get_mut(&Difficulty::Hard).unwrap().chart =
            Arc::new(Chart { notes: notes.to_vec(), ..Default::default() });
    });
    (0..30).for_each(|_| r.frame());
    let line = vec2(1700.0, 104.0);
    r.click(line);
    assert!((r.ed.transport.at() - 20.0).abs() < 1e-6);
    r.click(line);
    assert!((r.ed.transport.at() - 24.0).abs() < 1e-6);
    r.click(line);
    assert!((r.ed.transport.at() - 20.0).abs() < 1e-6);
}

#[test]
fn the_wheel_steps_snaps_and_zooms() {
    let mut r = Rig::new("wheel");
    r.go(r.flat(960, Row::Red));
    let at = |r: &Rig| r.ed.tempo().ticks(r.ed.transport.at()).round() as Tick - FREE * PPQ;
    let mut turn = |notches: f32, mods| {
        r.cx.desk.mods = mods;
        r.cx.desk.wheel(notches);
        r.frame();
        r.cx.desk.mods = Mods::NONE;
        (at(&r), SNAPS[r.ed.transport.snap].1, r.ed.compose.zoom)
    };
    assert_eq!(turn(-2.0, Mods::NONE), (240, "1/4", 260.0));
    assert_eq!(turn(1.0, Mods::CTRL), (240, "1/6", 260.0));
    let (at, snap, zoom) = turn(1.0, Mods { alt: true, ..Mods::NONE });
    assert_eq!((at, snap), (240, "1/6"));
    assert!(zoom > 260.0);
}

#[test]
fn a_song_opens_where_it_was_left() {
    let mut rig = Rig::new("place");
    let dir = rig.ed.doc.dir().to_path_buf();
    // An empty harder chart must not be preferred.
    rig.ed.doc.edit("Add", |p| {
        let tap = |tick| Note { tick, lane: Lane::Green, kind: NoteKind::Tap };
        p.charts.get_mut(&Difficulty::Hard).unwrap().chart =
            Arc::new(Chart { notes: vec![tap(40 * PPQ), tap(41 * PPQ)], ..Default::default() });
        p.charts.insert(Difficulty::Expert, djc_edit::Sheet { level: 8, chart: Arc::default() });
    });
    rig.ed.doc.save().unwrap();
    let open = |cx: &mut Cx| Editor::new(cx, Document::open(&dir).unwrap());
    let first = open(&mut rig.cx);
    assert_eq!(first.difficulty, Difficulty::Hard);
    assert!((first.transport.at() - first.tempo().seconds(36 * PPQ)).abs() < 1e-6);

    let mut ed = first.at(&mut rig.cx, Tab::Compose, 7.5);
    ed.difficulty = Difficulty::Expert;
    ed.leave(&mut rig.cx, Leave::Back);
    let again = open(&mut rig.cx);
    assert_eq!((again.difficulty, again.transport.at()), (Difficulty::Expert, 7.5));

    // The remembered chart was deleted.
    rig.ed.doc.edit("Delete", |p| _ = p.charts.remove(&Difficulty::Expert));
    rig.ed.doc.save().unwrap();
    assert_eq!(open(&mut rig.cx).difficulty, Difficulty::Hard);
}

#[test]
fn a_song_is_exported_as_it_is_on_the_screen() {
    const EXPORT: Vec2 = vec2(1807.0, 35.0);
    let mut rig = Rig::new("export");
    let zip = rig.root.join("exports/sampler.zip");
    // Nothing to play without notes.
    rig.click(EXPORT);
    assert!(!zip.exists() && rig.ed.toast.as_ref().unwrap().text.contains("cannot be exported yet"));
    rig.tool('2');
    rig.click(rig.far(480, Red));
    assert!(rig.ed.doc.dirty());
    rig.click(EXPORT);
    assert!(!rig.ed.doc.dirty(), "it is saved, too");
    assert!(rig.ed.toast.as_ref().unwrap().text.contains("sampler.zip"), "{}", rig.ed.toast.as_ref().unwrap().text);

    // Someone else plays the zip, then edits it.
    let theirs = rig.root.join("theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::copy(&zip, theirs.join("from a friend.zip")).unwrap();
    let lib = djc_song::Library::scan(&theirs);
    let [song] = &lib.songs[..] else { panic!("{:?}", lib.errors) };
    assert_eq!(song.chart(Difficulty::Hard).unwrap(), *rig.ed.chart().unwrap());
    let music = load_stems(song.stems(), 1.0, 48_000).recv().unwrap().unwrap();
    assert!(music.stems[3].is_some());
    let [entry] = &djc_edit::list(&theirs)[..] else { panic!("one song to edit") };
    let mut doc = entry.open(&theirs).unwrap();
    assert_eq!(doc.dir(), theirs.join("sampler"));
    assert_eq!(doc.save().unwrap(), djc_edit::Saved::Playable);
    assert_eq!(
        djc_edit::list(&theirs).iter().map(|e| e.zip().is_some()).collect::<Vec<_>>(),
        [false],
        "the folder counts from now on"
    );
}
