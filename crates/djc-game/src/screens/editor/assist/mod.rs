//! Assisted mapping: the song in sections of four bars, and for each of them a choice of moves to hear, see and place.
//!
//! One section goes around in a loop. What is tried out in it changes the sound and the highway, but not the project;
//! placing it is one edit. The music never stops: going to another section happens on the next beat.

mod draw;
mod mini;
#[cfg(test)]
mod tests;

use super::sound::SONGS;
use super::{Editor, Tab};
use crate::app::{Cx, Screen};
use crate::highway::Trial;
use crate::look;
use crate::screens::work::Step;
use djc_audio::Clip;
use djc_core::{Chart, Difficulty, PPQ, Tick};
use djc_edit::mix::{Mix, Sound};
use djc_edit::moves::{Board, Ear, Move, STEP, tape};
use djc_edit::{Project, Source};
use djc_ui::{Key, Mods, Rect};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

/// Choices on the first page.
const PAGE: usize = 8;
/// A change of the sound is ready this long before it is heard, on top of what the sound card has already. Seconds.
const LEAD: f64 = 0.06;
/// Laps of the loop that are drawn ahead. Even the slowest highway shows no more.
const LAPS: usize = 3;

/// What the songs were listened to with.
#[derive(Clone, PartialEq)]
pub(super) struct Basis {
    bpm: f64,
    sources: Vec<Source>,
}

impl Basis {
    fn of(p: &Project) -> Option<Self> {
        Some(Self { bpm: p.mix.as_ref()?.bpm, sources: p.sources.clone() })
    }
}

/// On the way to another section.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Jump {
    /// As soon as it is clear on which beat.
    Due,
    At(Tick),
}

/// What is heard and seen instead of the project.
struct Stage {
    mix: Mix,
    chart: Arc<Chart>,
    /// Song time from which on notes are only tried out.
    trial: Option<f64>,
}

/// A move on its way from its card to its section.
struct Stamp {
    spot: usize,
    slot: usize,
    what: Move,
    age: f32,
}

#[derive(Default)]
pub(super) struct Assist {
    listening: Option<(Basis, Receiver<Ear>)>,
    board: Option<Board>,
    /// Revision and difficulty that the lists below belong to.
    seen: Option<(u64, Difficulty)>,
    /// Bars that all sections are moved by.
    nudge: Tick,
    /// By section: the move that was placed there, and the number of notes.
    placed: Vec<Option<Move>>,
    count: Vec<usize>,
    /// Moves of another difficulty for sections that are empty in this one.
    fill: Option<(Difficulty, Vec<(usize, Move)>)>,
    here: usize,
    /// All moves, the most fitting first, and their notes. Stays as it is while the section is open.
    choices: Vec<Move>,
    charts: Vec<Chart>,
    /// The second page is open.
    more: bool,
    /// What is tried out. `None` is the section as it is.
    armed: Option<Move>,
    /// How far down its list the sample of each side is taken from.
    taste: [usize; 2],
    /// The card under the pointer, and whether it was the pointer that chose last.
    over: Option<usize>,
    by_mouse: bool,
    jump: Option<Jump>,
    /// Seconds that the jump has taken.
    waited: f32,
    /// Plays the whole song.
    all: bool,
    stage: Option<Stage>,
    /// Seconds since the section was opened, something was tried out, and a sample was changed.
    opened: f32,
    tried: f32,
    changed: [f32; 2],
    stamp: Option<Stamp>,
    tip: Option<(Rect, String)>,
}

/// Why there is nothing to choose from.
enum Obstacle {
    Wait(String, f32),
    /// With the name of a button that leads to the mix, if that helps.
    Stuck(String, Option<&'static str>),
}

impl Assist {
    pub fn mix(&self) -> Option<&Mix> {
        self.stage.as_ref().map(|s| &s.mix)
    }
    pub fn chart(&self) -> Option<Arc<Chart>> {
        self.stage.as_ref().map(|s| s.chart.clone())
    }
    /// Something is there to choose from.
    fn board(&self) -> Option<&Board> {
        self.board.as_ref().filter(|b| !b.spots.is_empty())
    }
    /// The choices on the open page.
    fn page(&self) -> &[Move] {
        let (first, more) = self.choices.split_at(self.choices.len().min(PAGE));
        if self.more { more } else { first }
    }

    fn arm(&mut self, what: Option<Move>) {
        if self.armed != what || self.all {
            (self.armed, self.all, self.tried, self.stage) = (what, false, 0.0, None);
        }
    }

    /// Ticks at which the open section starts and ends.
    fn span(&self) -> (Tick, Tick) {
        self.board().and_then(|b| b.spots.get(self.here)).map_or((0, 0), |s| (s.at, s.end))
    }
}

impl Editor {
    pub(super) fn start_assist(&mut self, cx: &mut Cx) {
        self.compose.cancel();
        self.compose.selection.clear();
        let old = Assist { opened: 60.0, changed: [60.0; 2], ..Default::default() };
        self.assist = Some(old);
        cx.play_sfx(|s| &s.confirm);
    }

    /// For captures: a choice in a section, with the playhead somewhere in it, from 0 to 1.
    pub fn show_assist(&mut self, cx: &mut Cx, spot: usize, slot: Option<usize>, part: f64) {
        self.start_assist(cx);
        (0..4).for_each(|_| _ = self.update(cx, 0.01));
        self.transport.pause(cx);
        self.open(cx, spot);
        let Some(a) = &mut self.assist else { return };
        let what = slot.and_then(|s| a.page().get(s).copied());
        a.arm(what);
        let (from, to) = a.span();
        let tempo = self.tempo();
        self.transport.seek(cx, tempo.seconds(from) + part * (tempo.seconds(to) - tempo.seconds(from)));
    }

    pub(super) fn stop_assist(&mut self, cx: &mut Cx) {
        if self.assist.take().is_some() {
            self.transport.pause(cx);
            self.transport.go_around(cx, None);
            self.auto = None;
        }
    }

    /// Before the sound is updated.
    pub(super) fn update_assist(&mut self, cx: &mut Cx, dt: f32) {
        let Some(a) = &mut self.assist else { return };
        [&mut a.opened, &mut a.tried, &mut a.waited].into_iter().chain(&mut a.changed).for_each(|t| *t += dt);
        if let Some(s) = &mut a.stamp {
            s.age += dt;
        }
        a.stamp.take_if(|s| s.age > draw::STAMP);
        if self.tab != Tab::Compose || !self.doc.project().charts.contains_key(&self.difficulty) {
            return self.stop_assist(cx);
        }
        self.listen_to_songs(cx);
        self.look_at_sections(cx);
        self.stay_in_section(cx);
        self.set_stage(cx);
    }

    /// After the playhead moved.
    pub(super) fn land(&mut self, cx: &mut Cx) {
        let (at, playing) = (self.transport.at(), self.transport.playing());
        let tempo = self.tempo();
        let Some(a) = &mut self.assist else { return };
        let Some(board) = a.board() else { return };
        let (from, to) = a.span();
        if a.jump.is_some() {
            if (tempo.seconds(from) - 1e-4..tempo.seconds(to)).contains(&at) {
                (a.jump, a.stage) = (None, None);
            } else if !playing || a.waited > 2.5 {
                // Paused on the way, or the sound got lost.
                (a.jump, a.stage) = (None, None);
                self.transport.seek(cx, tempo.seconds(from));
            }
        } else if a.all {
            let here = board.spot_at(tempo.ticks(at).round() as Tick);
            if !playing && at >= self.transport.length - 0.06 {
                // That was all of it.
                let last = board.spots.len() - 1;
                a.all = false;
                self.open(cx, last);
            } else if let Some(here) = here.filter(|&h| h != a.here) {
                self.show(here);
            }
        }
        self.set_stage(cx);
        let (trial, tried) =
            self.assist.as_ref().map_or((None, 0.0), |a| (a.stage.as_ref().and_then(|s| s.trial), a.tried));
        self.trial = trial.map(|from| Trial { from, age: if cx.offline { 9.0 } else { tried } });
    }

    fn listen_to_songs(&mut self, cx: &Cx) {
        let Some(basis) = Basis::of(self.doc.project()) else { return };
        let (Some(a), Some(sound)) = (&mut self.assist, &self.sound) else { return };
        if self.ear.as_ref().is_some_and(|e| e.0 == basis) {
            return;
        }
        if a.listening.as_ref().is_none_or(|l| l.0 != basis) {
            a.listening = djc_mix::listen(self.doc.project(), &sound.wants, &sound.materials).map(|rx| (basis, rx));
        }
        let heard = a.listening.as_ref().and_then(|l| if cx.offline { l.1.recv().ok() } else { l.1.try_recv().ok() });
        if let Some(ear) = heard {
            self.ear = a.listening.take().map(|l| (l.0, Arc::new(ear)));
            a.board = None;
        }
    }

    /// Finds the sections again after every change.
    fn look_at_sections(&mut self, cx: &mut Cx) {
        let now = (self.doc.revision(), self.difficulty);
        let p = self.doc.project();
        let (Some(a), Some(chart)) = (&mut self.assist, p.charts.get(&now.1)) else { return };
        if a.board.is_some() && a.seen == Some(now) {
            return;
        }
        let Some((_, ear)) = self.ear.as_ref().filter(|e| Basis::of(p).is_some_and(|b| e.0 == b)) else { return };
        let Some(board) = Board::new(p, ear.clone(), a.nudge) else { return };
        a.count = (0..board.spots.len()).map(|i| board.notes_in(i, &chart.chart)).collect();
        // The harder a chart is, the easier it is to tell which move it was made from.
        let hardest = p.charts.iter().next_back().map(|(&d, s)| (d, &s.chart));
        let old = std::mem::take(&mut a.placed);
        a.placed = (0..board.spots.len())
            .map(|i| {
                let guess = old.get(i).copied().flatten();
                let guess = hardest.and_then(|(d, c)| board.placed(i, c, d, guess)).or(guess);
                board.placed(i, &chart.chart, now.1, guess)
            })
            .collect();
        a.fill = p
            .charts
            .iter()
            .filter(|(d, _)| **d != now.1)
            .map(|(&d, s)| {
                let open = (0..board.spots.len()).filter(|&i| a.count[i] == 0);
                (d, open.filter_map(|i| Some((i, board.placed(i, &s.chart, d, None)?))).collect::<Vec<_>>())
            })
            .filter(|f| !f.1.is_empty())
            .max_by_key(|f| (f.1.len(), f.0));
        let fresh = a.board.as_ref().is_none_or(|b| b.spots.len() != board.spots.len());
        let turned = a.seen.is_some_and(|s| s.1 != now.1);
        (a.board, a.seen, a.stage) = (Some(board), Some(now), None);
        if a.board().is_none() {
            return;
        }
        if fresh {
            let start = self.near(self.transport.at());
            self.open(cx, start);
            self.transport.play(cx);
        } else if turned {
            self.draw_choices();
        }
    }

    /// The section at a song time, or the nearest one.
    fn near(&self, at: f64) -> usize {
        let tick = self.tempo().ticks(at).round() as Tick;
        let Some(board) = self.assist.as_ref().and_then(Assist::board) else { return 0 };
        board.spot_at(tick).unwrap_or(if tick < board.spots[0].at { 0 } else { board.spots.len() - 1 })
    }

    fn draw_choices(&mut self) {
        let (difficulty, Some(a)) = (self.difficulty, &mut self.assist) else { return };
        let Some(board) = &a.board else { return };
        a.charts = a.choices.iter().map(|&m| board.make(a.here, m, a.taste).chart(difficulty).clone()).collect();
    }

    /// Shows what fits a section.
    fn show(&mut self, to: usize) {
        let (difficulty, Some(a)) = (self.difficulty, &mut self.assist) else { return };
        let Some(board) = a.board.as_ref().filter(|b| to < b.spots.len()) else { return };
        let before: Vec<Move> = a.placed[..to].iter().flatten().copied().collect();
        a.choices = board.suited(to, difficulty, &before);
        // The one that is there already has to be on the first page.
        if let Some(i) = a.placed[to].and_then(|p| a.choices.iter().position(|&m| m == p)).filter(|&i| i >= PAGE) {
            let what = a.choices.remove(i);
            a.choices.insert(PAGE - 1, what);
        }
        (a.here, a.more, a.opened, a.stage) = (to, false, 0.0, None);
        self.draw_choices();
    }

    /// Goes to a section. While the song plays, on the next beat.
    fn open(&mut self, cx: &mut Cx, to: usize) {
        self.show(to);
        let (at, playing, tempo) = (self.transport.at(), self.transport.playing(), self.tempo());
        let Some(a) = &mut self.assist else { return };
        a.all = false;
        a.tried = 0.0;
        a.armed = if a.count[to] > 0 {
            None
        } else {
            // The pointer still rests on a card.
            let slot = a.over.filter(|_| a.by_mouse).unwrap_or(0);
            a.choices.get(slot).copied()
        };
        self.head_for(cx, at, playing, &tempo);
    }

    fn head_for(&mut self, cx: &mut Cx, at: f64, playing: bool, tempo: &djc_core::TempoMap) {
        let Some(a) = &mut self.assist else { return };
        let (from, to) = a.span();
        let there = (tempo.seconds(from) - 1e-4..tempo.seconds(to)).contains(&at);
        if there {
            a.jump = None;
        } else if playing {
            (a.jump, a.waited) = (Some(Jump::Due), 0.0);
        } else {
            a.jump = None;
            self.transport.seek(cx, tempo.seconds(from));
        }
    }

    /// The timeline moved the playhead while the song stands still.
    fn stay_in_section(&mut self, cx: &mut Cx) {
        if self.transport.playing() {
            return;
        }
        let at = self.transport.at();
        let tempo = self.tempo();
        let Some(a) = self.assist.as_ref().filter(|a| a.board().is_some() && a.jump.is_none() && !a.all) else {
            return;
        };
        let (from, to) = a.span();
        if !(tempo.seconds(from) - 1e-3..tempo.seconds(to)).contains(&at) {
            self.open(cx, self.near(at));
        }
    }

    /// The picture has jumped already, but the sound has not. It would never do so if it were told something new now.
    fn ahead_of_sound(&self, cx: &Cx) -> bool {
        let Some((from, to)) = self.transport.around().filter(|_| self.transport.playing()) else { return false };
        let heard = cx.audio.clock().at(djc_platform::host_time());
        (self.transport.at() - heard).abs() > (to - from).abs() / 2.0
    }

    /// The beat on which to leave for another section. `None` until the sound card is past the end of a loop.
    fn leaving(&self, cx: &Cx) -> Option<Tick> {
        if self.ahead_of_sound(cx) {
            return None;
        }
        let tempo = self.tempo();
        let at = self.transport.at();
        let soon = at + cx.audio.info().queued_ms / 1000.0 + LEAD;
        let end = match self.transport.around() {
            Some((from, to)) if from < to => Some(to),
            // On the way to somewhere else already.
            Some((from, to)) if at < from - 1e-3 => Some(to),
            _ => None,
        };
        let beat = (tempo.ticks(soon) / PPQ as f64).ceil() as Tick * PPQ;
        match end {
            Some(end) if soon > end => None,
            Some(end) => Some(beat.min(tempo.ticks(end).round() as Tick)),
            None => Some(beat),
        }
    }

    /// Makes what is heard and seen, and tells the player where to go around.
    fn set_stage(&mut self, cx: &mut Cx) {
        if self.assist.as_ref().is_some_and(|a| a.jump == Some(Jump::Due)) {
            let Some(beat) = self.leaving(cx) else { return };
            if let Some(a) = &mut self.assist {
                (a.jump, a.stage) = (Some(Jump::At(beat)), None);
            }
        }
        let (difficulty, tempo) = (self.difficulty, self.tempo());
        let p = self.doc.project();
        let Some(a) = &mut self.assist else { return };
        let Some(board) = a.board.as_ref().filter(|b| !b.spots.is_empty()) else { return };
        let (from, to) = a.span();
        let last = board.spots.last().map_or(to, |s| s.end);
        // Where the notes of this section begin on the way there.
        let begin = if let Some(Jump::At(beat)) = a.jump { beat } else { from };
        if a.stage.is_none() {
            let (Some(mix), Some(sheet)) = (&p.mix, p.charts.get(&difficulty)) else { return };
            let (mut mix, mut chart) = (mix.clone(), sheet.chart.clone());
            // Everything has to be heard here.
            mix.rows.iter_mut().for_each(|r| r.solo = false);
            let armed = a.armed.filter(|_| !a.all);
            if let Some(what) = armed {
                let made = board.make(a.here, what, a.taste);
                made.sound(&mut mix);
                chart = Arc::new(made.notes(&chart, difficulty));
            }
            let chart = match (a.all, a.jump) {
                (true, None) => chart,
                (true, _) => Arc::new(tape(&chart, begin, &[(from, last)])),
                (false, None) => Arc::new(tape(&chart, to, &[(from, to); LAPS])),
                (false, _) => Arc::new(tape(&chart, begin, &[(from, to); LAPS])),
            };
            a.stage = Some(Stage { mix, chart, trial: armed.map(|_| tempo.seconds(begin)) });
        }
        if self.ahead_of_sound(cx) {
            return;
        }
        let Some(a) = &self.assist else { return };
        let around = match a.jump {
            // Goes on without a jump.
            Some(_) if begin == from => None,
            Some(_) => Some((tempo.seconds(from), tempo.seconds(begin))),
            None if a.all => None,
            None => Some((tempo.seconds(from), tempo.seconds(to))),
        };
        self.transport.go_around(cx, around);
    }

    /// Hears a choice of the open page, or places the one that is heard.
    fn pick(&mut self, cx: &mut Cx, slot: usize) {
        let Some(a) = &mut self.assist else { return };
        let Some(&what) = a.page().get(slot) else { return };
        if a.armed == Some(what) && !a.all { self.place(cx) } else { a.arm(Some(what)) }
    }

    /// Writes what is tried out into the song, and goes on to the next section without notes.
    fn place(&mut self, cx: &mut Cx) {
        let Some(a) = &mut self.assist else { return };
        let (Some(board), Some(what), false) = (&a.board, a.armed, a.all) else { return };
        let made = board.make(a.here, what, a.taste);
        let slot = a.page().iter().position(|&m| m == what).unwrap_or(0);
        a.stamp = Some(Stamp { spot: a.here, slot, what, age: 0.0 });
        let here = a.here;
        self.doc.edit(&format!("Place {}", what.name()), |p| made.place(p));
        self.doc.settle();
        cx.play_sfx(|s| &s.thud);
        if let Some((_, auto)) = &mut self.auto {
            auto.highway_mut().cheer();
        }
        self.look_at_sections(cx);
        let Some(a) = &mut self.assist else { return };
        let n = a.count.len();
        // The nearest one after this, or else from the start.
        match (here + 1..n).chain(0..here).find(|&i| a.count[i] == 0) {
            Some(next) => self.open(cx, next),
            None => {
                cx.play_sfx(|s| &s.star);
                self.tell("All mapped!", look::ACID);
                self.play_all(cx);
            }
        }
    }

    /// Plays the song with everything that was placed, from the first section.
    fn play_all(&mut self, cx: &mut Cx) {
        self.show(0);
        let (at, playing, tempo) = (self.transport.at(), self.transport.playing(), self.tempo());
        let Some(a) = &mut self.assist else { return };
        (a.all, a.armed, a.stage) = (true, None, None);
        self.head_for(cx, at, playing, &tempo);
        if !playing {
            self.transport.go_around(cx, None);
            self.transport.play(cx);
        }
    }

    fn toggle_all(&mut self, cx: &mut Cx) {
        let Some(a) = &self.assist else { return };
        if a.all { self.open(cx, a.here) } else { self.play_all(cx) }
    }

    /// Changes the sample of a side, and plays it.
    fn change_sample(&mut self, cx: &mut Cx, side: usize, by: i32) {
        let Some(a) = &mut self.assist else { return };
        let Some(count) = a.board().map(|b| b.samples()[side] as i32).filter(|&n| n > 0) else { return };
        a.taste[side] = (a.taste[side] as i32 + by).rem_euclid(count) as usize;
        (a.changed[side], a.stage) = (0.0, None);
        self.draw_choices();
        self.play_sample(cx, side);
    }

    /// Where the chosen sample of a side is in the recording it is from, in seconds.
    fn sample_at(&self, side: usize) -> Option<(Sound, f64, f64)> {
        let a = self.assist.as_ref()?;
        let (voice, step) = a.board()?.word(side, a.taste[side])?;
        let sound = Sound::Song(voice);
        let want = self.sound.as_ref()?.wants.iter().find(|w| w.sound == sound)?;
        let length = self.doc.project().mix.as_ref()?.seconds_per_tick() * STEP as f64;
        let from = want.fit.first_bar + step as f64 * length;
        Some((sound, from, from + 3.0 * length))
    }

    fn play_sample(&self, cx: &mut Cx, side: usize) {
        let Some((sound, from, to)) = self.sample_at(side) else { return };
        let Some(material) = self.sound.as_ref().and_then(|s| s.materials.get(sound)) else { return };
        let clip = &material.clip;
        let place = |t: f64| ((t * clip.rate as f64).max(0.0) as usize).min(clip.frames.len());
        let mut frames = clip.frames[place(from)..place(to).max(place(from))].to_vec();
        let (n, fade) = (frames.len(), clip.rate as usize / 100);
        for (i, f) in frames.iter_mut().enumerate() {
            let k = (i.min(n - i) as f32 / fade as f32).min(1.0);
            *f = f.map(|v| v * k);
        }
        cx.audio.sfx(&Arc::new(Clip { rate: clip.rate, frames }), 1.6 * self.doc.project().song.gain, 0.0, 1.0);
    }

    /// Moves all sections by a bar.
    fn nudge_sections(&mut self, cx: &mut Cx, by: Tick) {
        let Some(a) = &mut self.assist else { return };
        a.nudge = (a.nudge + by).rem_euclid(4);
        (a.seen, a.armed) = (None, None);
        self.look_at_sections(cx);
        let to = self.near(self.transport.at());
        self.open(cx, to);
    }

    /// Writes the moves of another difficulty into this one.
    fn fill_difficulty(&mut self, cx: &mut Cx) {
        let difficulty = self.difficulty;
        let Some(a) = &mut self.assist else { return };
        let (Some(board), Some((from, moves))) = (&a.board, a.fill.take()) else { return };
        self.doc
            .edit(&format!("Fill {} from {}", difficulty.name(), from.name()), |p| board.fill(p, &moves, difficulty));
        self.doc.settle();
        cx.play_sfx(|s| &s.thud);
        self.look_at_sections(cx);
        if let Some(here) = self.assist.as_ref().map(|a| a.here) {
            self.open(cx, here);
        }
        self.tell(format!("Copied {} moves", moves.len()), look::ACID);
    }

    /// After an undo or redo: goes to the section that changed.
    pub(super) fn follow_undo(&mut self, cx: &mut Cx, before: &Project) {
        let old = self.assist.as_ref().map(|a| a.placed.clone()).unwrap_or_default();
        self.look_at_sections(cx);
        let Some(board) = self.assist.as_ref().and_then(Assist::board) else { return };
        let p = self.doc.project();
        let Some(spot) = (0..board.spots.len()).find(|&i| board.differs(i, before, p)) else { return };
        self.open(cx, spot);
        // What was taken back is still tried out, to choose from there.
        let Some(a) = self.assist.as_mut().filter(|a| a.count[spot] == 0 && !(a.by_mouse && a.over.is_some())) else {
            return;
        };
        if let Some(what) = old.get(spot).copied().flatten() {
            a.arm(Some(what));
            a.more = a.choices.iter().position(|&m| m == what).is_some_and(|i| i >= PAGE);
        }
    }

    fn step_section(&mut self, cx: &mut Cx, by: i32) {
        let Some(a) = &self.assist else { return };
        let to = (a.here as i32 + by).clamp(0, a.count.len() as i32 - 1) as usize;
        if to != a.here || a.all {
            self.open(cx, to);
        }
    }

    fn assist_keys(&mut self, cx: &mut Cx) {
        if cx.desk.take(Key::Escape, Mods::NONE) || cx.desk.take(Key::Char('a'), Mods::NONE) {
            return self.stop_assist(cx);
        }
        if self.assist.as_ref().is_none_or(|a| a.board().is_none()) {
            return;
        }
        for slot in 0..PAGE {
            if cx.desk.take(Key::Char(char::from(b'1' + slot as u8)), Mods::NONE) {
                if let Some(a) = &mut self.assist {
                    a.by_mouse = false;
                }
                self.pick(cx, slot);
            }
        }
        if cx.desk.take(Key::Enter, Mods::NONE) {
            self.place(cx);
        }
        let mut times = |key| cx.desk.take_repeating(key, Mods::NONE) as i32;
        let by = times(Key::Right) + times(Key::PageDown) - times(Key::Left) - times(Key::PageUp);
        if by != 0 {
            self.step_section(cx, by);
        }
        for (key, by) in [(Key::Home, -i32::from(u16::MAX)), (Key::End, i32::from(u16::MAX))] {
            if cx.desk.take(key, Mods::NONE) {
                self.step_section(cx, by);
            }
        }
        for (side, key) in ['q', 'w'].into_iter().enumerate() {
            for (mods, by) in [(Mods::NONE, 1), (Mods::SHIFT, -1)] {
                if cx.desk.take(Key::Char(key), mods) {
                    self.change_sample(cx, side, by);
                }
            }
        }
        let mut take = |key| cx.desk.take(Key::Char(key), Mods::NONE);
        let (as_is, more, all, fill) = (take('0'), take('m'), take('p'), take('f'));
        if let Some(a) = &mut self.assist {
            a.more ^= more;
            if as_is {
                a.arm(None);
            }
        }
        if all {
            self.toggle_all(cx);
        }
        if fill {
            self.fill_difficulty(cx);
        }
    }

    fn obstacle(&self) -> Option<Obstacle> {
        use Obstacle::{Stuck, Wait};
        let a = self.assist.as_ref()?;
        let p = self.doc.project();
        let (Some(sound), Some(_)) = (&self.sound, &p.mix) else { return Some(Stuck("No mix".into(), None)) };
        if p.sources.len() < 2 {
            return Some(Stuck("Needs two songs".into(), None));
        }
        if let Some((song, work)) = sound.work.iter().enumerate().take(2).find(|w| !sound.has_stems(w.0)) {
            return Some(match &work.stems {
                Step::Failed(why) => Stuck(format!("No stems for {}: {why}", SONGS[song]), Some("GO TO MIX")),
                Step::Off => Stuck("Needs the stems of both songs".into(), Some("GO TO MIX")),
                Step::Running(job) => Wait(job.stage().into(), job.part()),
                _ => Wait("Loading".into(), 0.0),
            });
        }
        if let Some(why) = sound.materials.failure() {
            return Some(Stuck(format!("Could not load: {why}"), None));
        }
        match &a.board {
            None => Some(Wait("Listening".into(), 0.0)),
            Some(b) if b.spots.is_empty() => Some(Stuck("The mix is too short".into(), None)),
            _ => None,
        }
    }
}
