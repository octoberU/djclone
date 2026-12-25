//! Window to check and correct the beats of one song. Plays it alone, with a click on every beat.

use super::Editor;
use super::parts::lamp;
use crate::app::Cx;
use crate::screens::editor::transport::{Transport, stamp};
use crate::screens::work::Step;
use crate::widgets::{Look, Number, button, caption, card, number, text};
use crate::{look, theme};
use djc_analysis::{Onsets, find_beat};
use djc_audio::{Clip, Music, Piece, Plan, Strip};
use djc_core::{PPQ, TempoMap};
use djc_edit::Timed;
use djc_edit::mix::{Fit, main_bpm};
use djc_mix::{Materials, RATE, Want};
use djc_ui::{Align, Canvas, Cursor, Face, Id, Key, Mods, Paint, Rect, rgba, vec2};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

const AT: Rect = Rect::new(60.0, 180.0, 1800.0, 800.0);
const WAVE: Rect = Rect::new(AT.x + 30.0, AT.y + 170.0, AT.w - 60.0, 260.0);
/// Fewer taps are too inaccurate.
const TAPS: usize = 5;

pub struct Panel {
    song: usize,
    sounds: Materials,
    want: Want,
    transport: Transport,
    /// Seconds at the left edge, and layout units per second.
    left: f64,
    zoom: f32,
    clicks: bool,
    /// Tempo and click setting of the current sound.
    made: Option<(TempoMap, bool)>,
    /// Song time of each tap.
    taps: Vec<f64>,
    listening: Option<Receiver<Onsets>>,
    onsets: Option<Onsets>,
    /// Mouse x and tempo at the start of the drag.
    grab: Option<(f32, TempoMap)>,
}

impl Editor {
    pub(super) fn open_timing(&mut self, song: usize) {
        let p = self.doc.project();
        let Some(source) = p.sources.get(song) else { return };
        let Some(file) = self.doc.path(&source.file) else { return };
        let end = source.length.max(0.001);
        let want = Want {
            sound: djc_edit::mix::Sound::Song(djc_edit::mix::Voice { song, part: djc_edit::mix::Part::Full }),
            level: Some(file.clone()),
            file,
            fit: Fit { knots: vec![(0.0, 0.0), (end, end)], first_bar: 0.0 },
            keep_pitch: true,
            semitones: 0,
        };
        self.mix.timing = Some(Panel {
            song,
            sounds: Materials::new(self.doc.dir().join("cache")),
            want,
            transport: Transport::new(source.tempo.clone(), source.length),
            left: (source.tempo.offset - 0.5).max(-0.2),
            zoom: 220.0,
            clicks: true,
            made: None,
            taps: vec![],
            listening: None,
            onsets: None,
            grab: None,
        });
    }

    fn close_timing(&mut self, cx: &mut Cx) {
        if let Some(mut p) = self.mix.timing.take() {
            p.transport.pause(cx);
        }
        self.doc.settle();
    }

    /// Call once per frame.
    pub fn update_timing(&mut self, cx: &mut Cx) {
        let Some(p) = &mut self.mix.timing else { return };
        let Some(source) = self.doc.project().sources.get(p.song) else {
            self.mix.timing = None;
            return;
        };
        if cx.offline {
            p.sounds.finish(std::slice::from_ref(&p.want));
        } else {
            p.sounds.update(std::slice::from_ref(&p.want));
        }
        let Some(sound) = p.sounds.get(p.want.sound) else { return };
        if p.onsets.is_none() && p.listening.is_none() {
            let (tx, rx) = channel();
            let clip = sound.clip.clone();
            std::thread::spawn(move || _ = tx.send(Onsets::new(&clip)));
            p.listening = Some(rx);
        }
        if let Some(o) = p.listening.as_ref().and_then(|rx| rx.try_recv().ok()) {
            p.onsets = Some(o);
        }
        let now = (source.tempo.clone(), p.clicks);
        if p.made.as_ref() != Some(&now) {
            let plan = with_clicks(&sound.clip, source.length, &source.tempo, p.clicks);
            // Only the clicks move, so playback can continue.
            p.transport.replace(
                cx,
                Arc::new(Music { stems: Default::default(), gain: 1.0, live: Some(Arc::new(plan)), around: None }),
                &TempoMap::constant(60.0, 0.0),
                source.length,
            );
            p.made = Some(now);
        }
        p.transport.gains(cx, [1.0; 4]);
        p.transport.update(cx);
    }

    pub fn draw_timing_window(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let Some(mut p) = self.mix.timing.take() else { return };
        let Some(source) = self.doc.project().sources.get(p.song).cloned() else { return };
        let area = c.bounds();
        c.rect(area.shift(-area.w / 2.0, -area.h / 2.0).grow(area.w), 0.0, rgba(0, 0.72));
        let name = ["A", "B"][p.song.min(1)];
        card(c, cx, AT, WAVE.x - AT.x, &format!("Beats of song {name}: {}", source.title), look::CREAM);
        let x = WAVE.x;
        text(
            c,
            cx,
            x,
            AT.y + 100.0,
            21.0,
            look::DUST,
            "Play the song and listen: the clicks must fall together with the drums. Drag the wave to shift all beats at once.",
        );

        let tempo = &source.tempo;
        let view = Beats { left: p.left, zoom: p.zoom };
        c.rect(WAVE, 0.0, look::WELL);
        c.scope(|c| {
            c.clip(Rect::new(WAVE.x, WAVE.y - 30.0, WAVE.w, WAVE.h + 30.0));
            p.draw_wave(cx, c, &view, [theme::GREEN, theme::BLUE][p.song.min(1)].scale(0.75));
            draw_beats(cx, c, &view, tempo, source.length);
            for &(from, to) in &source.unsure {
                c.rect(Rect::new(view.x(from), WAVE.y, view.x(to) - view.x(from), WAVE.h), 0.0, theme::RED.fade(0.16));
            }
            c.rect(
                Rect::new(view.x(p.transport.at()) - 1.5, WAVE.y - 6.0, 3.0, WAVE.h + 6.0),
                0.0,
                Paint::from(look::CREAM).glow(6.0, rgba(0xffffff, 0.3)),
            );
        });
        self.shift_by_hand(cx, &mut p, &view, tempo);
        if p.transport.playing()
            && !(0.02..0.9).contains(&((p.transport.at() - p.left) * p.zoom as f64 / WAVE.w as f64))
        {
            p.left = p.transport.at() - 0.1 * (WAVE.w / p.zoom) as f64;
        }

        let y = WAVE.bottom() + 24.0;
        let playing = p.transport.playing();
        if button(
            c,
            cx,
            "beat play",
            Rect::new(x, y, 150.0, 54.0),
            if playing { "PAUSE" } else { "PLAY" },
            if p.transport.music.is_some() { Look::Main } else { Look::Off },
        ) || cx.desk.take(Key::Space, Mods::NONE)
        {
            p.transport.toggle(cx);
        }
        if button(
            c,
            cx,
            "beat clicks",
            Rect::new(x + 160.0, y, 130.0, 54.0),
            "CLICKS",
            if p.clicks { Look::On } else { Look::Plain },
        ) {
            p.clicks ^= true;
        }
        text(c, cx, x + 310.0, y + 36.0, 26.0, look::CREAM, &stamp(p.transport.at()));
        if button(c, cx, "beat start", Rect::new(x + 460.0, y, 200.0, 54.0), "TO THE START", Look::Plain) {
            p.transport.seek(cx, 0.0);
            p.left = -0.2;
        }
        if let Some(&(from, _)) = source.unsure.iter().find(|u| u.0 > p.transport.at() + 0.5).or(source.unsure.first())
            && button(c, cx, "beat unsure", Rect::new(x + 670.0, y, 290.0, 54.0), "NEXT UNSURE PLACE", Look::Main)
        {
            p.transport.seek(cx, from);
            p.left = from - 1.0;
        }
        self.draw_corrections(cx, c, &mut p, &source, y + 104.0);

        let close = button(
            c,
            cx,
            "beat close",
            Rect::new(AT.right() - 180.0, AT.bottom() - 74.0, 150.0, 54.0),
            "DONE",
            Look::Main,
        );
        self.mix.timing = Some(p);
        if cx.desk.take(Key::Char('z'), Mods::CTRL) {
            self.undo(cx, true);
        }
        if cx.desk.take(Key::Char('y'), Mods::CTRL) {
            self.undo(cx, false);
        }
        if close || cx.desk.take(Key::Escape, Mods::NONE) || cx.desk.take(Key::Enter, Mods::NONE) {
            self.close_timing(cx);
        }
    }

    /// Dragging the waveform shifts the beats, dragging the strip above it moves the playhead.
    fn shift_by_hand(&mut self, cx: &mut Cx, p: &mut Panel, view: &Beats, tempo: &TempoMap) {
        let top = Rect::new(WAVE.x, WAVE.y - 30.0, WAVE.w, 30.0);
        let t = cx.desk.touch(Id::new("beat ruler"), top);
        if t.hover {
            cx.desk.cursor = Cursor::Hand;
        }
        if t.started {
            p.transport.seek(cx, view.time(cx.desk.pointer.x));
        }
        let t = cx.desk.touch(Id::new("beat wave"), WAVE);
        if t.hover {
            cx.desk.cursor = Cursor::Sideways;
        }
        if t.started {
            p.grab = Some((cx.desk.pointer.x, tempo.clone()));
        }
        match &p.grab {
            Some((x, before)) if t.held => {
                let by = ((cx.desk.pointer.x - x) / p.zoom) as f64;
                if by != 0.0 {
                    let moved = TempoMap { offset: before.offset + by, changes: before.changes.clone() };
                    let song = p.song;
                    self.doc.edit_merged("Shift the beats", "shift beats", |p| p.set_timing(song, moved, Timed::Hand));
                }
            }
            Some(_) => {
                p.grab = None;
                self.doc.settle();
            }
            None => {}
        }
        let alt = cx.desk.mods.alt;
        let notches = cx.desk.wheel_over(Rect::new(WAVE.x, top.y, WAVE.w, WAVE.h + top.h));
        if alt && notches != 0.0 {
            let at = view.time(cx.desk.pointer.x);
            p.zoom = (p.zoom * 1.25f32.powf(notches)).clamp(20.0, 4000.0);
            p.left = at - ((cx.desk.pointer.x - WAVE.x) / p.zoom) as f64;
        } else {
            p.left -= (notches * WAVE.w * 0.12 / p.zoom) as f64;
        }
        p.left = p.left.clamp(-1.0, p.transport.length);
    }

    fn draw_corrections(&mut self, cx: &mut Cx, c: &mut Canvas, p: &mut Panel, source: &djc_edit::Source, y: f32) {
        let song = p.song;
        let x = WAVE.x;
        const H: f32 = 48.0;
        caption(c, cx, x, y, "First bar at");
        let mut offset = source.tempo.offset * 1000.0;
        if number(
            c,
            cx,
            "beat offset",
            Rect::new(x, y, 270.0, H),
            &mut offset,
            &Number { range: -10_000.0..=600_000.0, step: 5.0, decimals: 0, unit: "ms" },
        ) {
            let by = offset / 1000.0 - source.tempo.offset;
            self.doc.edit_merged("Shift the beats", "beat offset", |p| p.shift_timing(song, by));
        }
        let x = x + 300.0;
        caption(c, cx, x, y, "Bars start a beat");
        for (i, (name, by)) in [("EARLIER", -1), ("LATER", 1)].into_iter().enumerate() {
            if button(c, cx, ("bar", i), Rect::new(x + i as f32 * 126.0, y, 120.0, H), name, Look::Plain) {
                self.doc.edit("Move the bars", |p| p.move_bar(song, by));
            }
        }
        let x = x + 282.0;
        caption(c, cx, x, y, "Tempo");
        let main = main_bpm(&source.tempo, source.length);
        if source.tempo.changes.len() == 1 {
            let mut bpm = main;
            if number(
                c,
                cx,
                "beat bpm",
                Rect::new(x, y, 290.0, H),
                &mut bpm,
                &Number { range: 30.0..=400.0, step: 0.1, decimals: 3, unit: "BPM" },
            ) {
                let tempo = TempoMap::constant(bpm, source.tempo.offset);
                self.doc.edit_merged("Change the song's tempo", "beat bpm", |p| p.set_timing(song, tempo, Timed::Hand));
            }
        } else {
            text(c, cx, x, y + 32.0, 22.0, look::CREAM, &format!("{} changes", source.tempo.changes.len() - 1));
            if button(c, cx, "one tempo", Rect::new(x + 120.0, y, 170.0, H), "ONE TEMPO", Look::Plain) {
                let tempo = TempoMap::constant(main, source.tempo.offset);
                self.doc.edit("Use one tempo", |p| p.set_timing(song, tempo, Timed::Hand));
            }
        }
        let x = x + 308.0;
        for (i, (name, k)) in [("HALF", 0.5), ("DOUBLE", 2.0)].into_iter().enumerate() {
            let look = if (30.0..=400.0).contains(&(main * k)) { Look::Plain } else { Look::Off };
            if button(c, cx, ("beat scale", i), Rect::new(x + i as f32 * 118.0, y, 112.0, H), name, look) {
                self.doc.edit("Count the beats differently", |p| p.scale_timing(song, k));
            }
        }
        let x = x + 266.0;
        caption(c, cx, x, y, if p.transport.playing() { "Tap along (T)" } else { "Play, then tap along" });
        let tapped = if p.taps.is_empty() { "TAP".to_string() } else { format!("TAP {}", p.taps.len()) };
        let tap = lamp(c, cx, "beat tap", Rect::new(x, y, 150.0, H), &tapped, false, look::ACID)
            || cx.desk.take(Key::Char('t'), Mods::NONE);
        if tap && p.transport.playing() {
            self.tap(p, source);
        }
        let x = x + 250.0;
        let work = self.sound.as_ref().and_then(|s| s.work.get(song));
        let running = work.is_some_and(|w| w.timing.running());
        let off = running || work.is_none_or(|w| !w.finds_beats);
        if button(
            c,
            cx,
            "find again",
            Rect::new(x, y, 170.0, H),
            if running { "SEARCHING…" } else { "FIND AGAIN" },
            if off { Look::Off } else { Look::Plain },
        ) {
            // Discards corrections. Can be undone.
            self.doc.edit("Find the beat again", |p| p.sources[song].timed = Timed::Guess);
            if let Some(w) = self.sound.as_mut().and_then(|s| s.work.get_mut(song)) {
                w.timing = Step::Waiting;
            }
        }
        let how = match source.timed {
            Timed::Guess => "This beat is a first guess.",
            Timed::Tool => "This beat was found by the timing tool.",
            Timed::Hand => "You corrected this beat, so nothing else will change it.",
        };
        text(c, cx, WAVE.x, AT.bottom() - 40.0, 21.0, look::DUST, how);
    }

    /// Taps give a rough tempo and the start of a bar. The recording refines both.
    fn tap(&mut self, p: &mut Panel, source: &djc_edit::Source) {
        let at = p.transport.at();
        if p.taps.last().is_some_and(|&l| !(0.0..2.5).contains(&(at - l))) {
            p.taps.clear();
        }
        p.taps.push(at);
        let Some((bpm, first)) = tapped(&p.taps) else { return };
        let (mut bpm, mut near) = (bpm, first);
        if let Some(o) = &p.onsets {
            let beat = find_beat(o, Some(bpm));
            if (beat.bpm / bpm - 1.0).abs() < 0.04 {
                bpm = beat.bpm;
                let length = 60.0 / bpm;
                near = beat.offset + ((first - beat.offset) / length).round() * length;
            }
        }
        // The first tap is the first beat of a bar.
        let tempo = TempoMap::constant(bpm, near.rem_euclid(240.0 / bpm));
        if tempo != source.tempo {
            let song = p.song;
            self.doc.edit_merged("Tap the tempo", "tap", |p| p.set_timing(song, tempo, Timed::Hand));
        }
    }
}

/// BPM and time of the first tap, by linear regression.
fn tapped(taps: &[f64]) -> Option<(f64, f64)> {
    if taps.len() < TAPS {
        return None;
    }
    let n = taps.len() as f64;
    let (x, y) = ((n - 1.0) / 2.0, taps.iter().sum::<f64>() / n);
    let (over, under) = taps
        .iter()
        .enumerate()
        .fold((0.0, 0.0), |(o, u), (i, t)| (o + (i as f64 - x) * (t - y), u + (i as f64 - x).powi(2)));
    let beat = over / under;
    let bpm = 60.0 / beat;
    (30.0..=400.0).contains(&bpm).then_some((bpm, y - x * beat))
}

/// The song with a click on every beat, higher on the first of a bar.
fn with_clicks(song: &Arc<Clip>, length: f64, tempo: &TempoMap, clicks: bool) -> Plan {
    let rate = RATE as f64;
    let piece = |audio: &Arc<Clip>, at: f64, frames: f64, lane, gain| Piece {
        audio: audio.clone(),
        lane,
        start: at,
        end: at + frames,
        offset: -at,
        speed: 1.0,
        gain,
        fade_in: (at, 0.0),
        fade_out: (at + frames, 0.0),
    };
    let mut pieces = vec![piece(song, 0.0, song.frames.len() as f64, 0, 0.7)];
    if clicks {
        let sounds = [1760.0, 1175.0].map(|hz: f32| {
            let frames = (0..RATE / 25)
                .map(|i| i as f32 / RATE as f32)
                .map(|t| [(t * hz * std::f32::consts::TAU).sin() * (-t * 120.0).exp(); 2])
                .collect();
            Arc::new(Clip { rate: RATE, frames })
        });
        let first = (tempo.beat(0.0)).ceil() as i32;
        for beat in first.. {
            let at = tempo.seconds(beat * PPQ);
            if at >= length {
                break;
            }
            let sound = &sounds[(beat.rem_euclid(4) != 0) as usize];
            pieces.push(piece(sound, (at * rate).round(), sound.frames.len() as f64, 3, 0.8));
        }
    }
    Plan {
        rate: RATE,
        length: length * rate,
        strips: vec![Strip { gain: 1.0, pieces, ..Default::default() }],
        ..Default::default()
    }
}

struct Beats {
    left: f64,
    zoom: f32,
}

impl Beats {
    fn x(&self, t: f64) -> f32 {
        WAVE.x + ((t - self.left) * self.zoom as f64).clamp(-1e5, 1e5) as f32
    }
    fn time(&self, x: f32) -> f64 {
        self.left + ((x - WAVE.x) / self.zoom) as f64
    }
}

impl Panel {
    pub fn pause(&mut self, cx: &mut Cx) {
        self.transport.pause(cx);
    }

    fn draw_wave(&self, cx: &mut Cx, c: &mut Canvas, view: &Beats, color: djc_ui::Color) {
        let Some(sound) = self.sounds.get(self.want.sound) else {
            text(c, cx, WAVE.x + 24.0, WAVE.center().y, 24.0, look::DUST, "Loading sound…");
            return;
        };
        const COLUMN: f32 = 2.0;
        let (mid, half) = (WAVE.center().y, WAVE.h * 0.46);
        for i in 0..(WAVE.w / COLUMN) as usize {
            let x = WAVE.x + i as f32 * COLUMN;
            let (lo, hi) = sound.wave.range(view.time(x), view.time(x + COLUMN));
            if lo != 0.0 || hi != 0.0 {
                c.rect(Rect::new(x, mid - hi * half, COLUMN - 0.4, ((hi - lo) * half).max(1.0)), 0.0, color);
            }
        }
    }
}

fn draw_beats(cx: &mut Cx, c: &mut Canvas, view: &Beats, tempo: &TempoMap, length: f64) {
    let first = tempo.beat(view.time(WAVE.x).max(0.0)).ceil() as i32;
    let every = if 60.0 / tempo.bpm_at(view.left) as f32 * view.zoom > 9.0 { 1 } else { 4 };
    for beat in (first..).filter(|b| b.rem_euclid(every) == 0) {
        let t = tempo.seconds(beat * PPQ);
        if t > length || view.x(t) > WAVE.right() {
            break;
        }
        let bar = beat.rem_euclid(4) == 0;
        let up = if bar { 26.0 } else { 0.0 };
        c.rect(
            Rect::new(view.x(t) - 1.0, WAVE.y - up, 2.0, WAVE.h + up),
            0.0,
            rgba(0xffffff, if bar { 0.9 } else { 0.35 }),
        );
        if bar {
            c.text(
                &mut cx.fonts,
                Face::Regular,
                &(beat.div_euclid(4) + 1).to_string(),
                vec2(view.x(t) + 6.0, WAVE.y - 9.0),
                18.0,
                Align::Left,
                look::DUST,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_become_a_tempo() {
        // Uneven taps, the errors average out.
        let taps: Vec<f64> = (0..12).map(|i| 3.0 + i as f64 * 0.5 + [0.01, -0.012, 0.004][i % 3]).collect();
        let (bpm, first) = tapped(&taps).unwrap();
        assert!((bpm - 120.0).abs() < 0.5 && (first - 3.0).abs() < 0.01, "{bpm} {first}");
        assert!(tapped(&taps[..3]).is_none());
    }

    #[test]
    fn clicks_fall_on_the_beats() {
        let song = Arc::new(Clip { rate: RATE, frames: vec![[0.0; 2]; RATE as usize * 4] });
        let out = with_clicks(&song, 4.0, &TempoMap::constant(120.0, 0.25), true).bake();
        let loud = |t: f64| out[3][(t * RATE as f64) as usize..][..480].iter().any(|f| f[0].abs() > 0.3);
        assert!(loud(0.25) && loud(0.75) && loud(3.75) && !loud(0.5));
    }
}
