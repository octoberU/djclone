//! The record highway: turns a chart and the state of play into shapes.

pub mod camera;
mod draw;
pub mod effects;
mod meter;
mod notes;
pub mod palette;
mod track;
pub mod zones;

use camera::{FAR, NEAR, PLAY_ANGLE, TURN_RATE, UNIT};
use djc_core::{
    Compiled, CompiledNote, CompiledSpike, Event, FaderPos, Freestyle, Lane, LaneState, NoteKind, Phase, ScratchDir,
    Session,
};
use djc_ui::anim::{Ease, Spring};
use djc_ui::{Beam, Canvas, Color, Fonts, Paint, ShapeKind, Vec2, rgb, vec2};
use draw::{ALONG, Bend, Line, along};
use effects::Effects;
use notes::Skin;
use std::collections::VecDeque;
use std::sync::Arc;
use track::{LANES, Track};

/// Radii of the beat marks on both sides of the lanes.
const TICKS: [f32; 2] = [5.48620, 4.85041];

/// The edges of the record that burn, and how far the flames reach out from them.
const EDGES: [(f32, f32); 2] = [(5.4970, 0.19), (4.8900, -0.08)];

/// How fast light runs up a lane after a hit, in radians a second.
const FRONT: f32 = 0.60;
/// Half the length of the gradient at both ends of a euphoria phrase.
const BLEND: f32 = 0.010;

/// Animation state of a lane's color.
#[derive(Clone, Copy)]
struct Tone {
    /// Seconds since the track's first hit, `None` before it. The color spreads up the lane from then on.
    started: Option<f32>,
    /// 1 while the track plays, falling to 0 when a miss cuts it.
    life: f32,
    /// Seconds since the last hit, which sends light up the lane.
    pulse: f32,
    /// Seconds since the last mistake.
    fault: f32,
    /// How strongly the lane shakes while it is played wrong.
    wrong: f32,
}

impl Tone {
    const LONG_AGO: f32 = 60.0;

    fn of(state: LaneState) -> Self {
        Self {
            started: (state != LaneState::Waiting).then_some(Self::LONG_AGO),
            life: (state != LaneState::Cut) as u8 as f32,
            pulse: Self::LONG_AGO,
            fault: Self::LONG_AGO,
            wrong: 0.0,
        }
    }

    /// `wrong` while the crossfader is not where this lane needs it.
    fn update(&mut self, dt: f32, state: LaneState, wrong: bool) {
        (self.pulse, self.fault) = (self.pulse + dt, self.fault + dt);
        self.started = match state {
            LaneState::Waiting => None,
            _ => Some(self.started.map_or(0.0, |s| s + dt)),
        };
        self.wrong = if wrong { (self.wrong + dt / 0.12).min(1.0) } else { (self.wrong - dt / 0.35).max(0.0) };
        // Cuts out in 0.1 s, comes back over 0.5 s.
        self.life =
            if state == LaneState::Cut { (self.life - dt / 0.10).max(0.0) } else { (self.life + dt / 0.5).min(1.0) };
    }

    /// How the light of the lane is torn next to the knob after a mistake, see [`Beam::shake`].
    fn shake(&self, clock: f32) -> [f32; 3] {
        const LIFE: f32 = 0.75;
        const REACH: f32 = 230.0;
        let left = (1.0 - self.fault / LIFE).max(0.0);
        [clock, (left * left * (3.0 - 2.0 * left)).max(0.8 * self.wrong), REACH]
    }
}

pub struct Highway {
    chart: Arc<Compiled>,
    track: Track,
    cue_source: std::sync::Weak<djc_audio::Music>,
    cue_due: Option<f32>,
    pending_cues: Option<std::sync::mpsc::Receiver<Vec<track::Hint>>>,
    beats: Vec<f64>,
    /// Length of the longest note, in seconds.
    longest: f64,
    /// Lane speed; 1 matches the reference.
    pub speed: f32,
    /// Shown as a mirror image, for a deck with its buttons on the right.
    pub flipped: bool,
    fx: Effects,
    slide: [Spring; 3],
    press: [Spring; 3],
    tone: [Tone; 3],
    /// Indices of the chart notes sharing each scratch strip.
    scratches: Vec<Vec<usize>>,
    /// The note before each one on the same strip.
    before: Vec<Option<usize>>,
    /// How far the effects dial pulls the lanes to a side, -1 to 1, and the zone in which it was turned last.
    pull: Spring,
    pulled: Option<usize>,
    glitter: f32,
    /// Where the knobs of green and blue were lately, where the crossfader is free. By song time.
    trail: VecDeque<(f64, [f32; 2])>,
    /// How far everything is bathed in euphoria, 0 to 1, and how far in a rewind.
    euphoria: f32,
    rewind: f32,
    /// Speed of the platter under the player's hand, where 1 is the speed of the song. Without one, the bot's.
    pub hand: Option<f32>,
    /// Lanes that the bot is about to press.
    pub arming: [bool; 3],
    /// How much later than the session's time a frame is seen, in seconds.
    pub ahead_of_play: f64,
    /// Whether the record spins back right now.
    pub spinning_back: bool,
    /// Seconds until lightning runs along the edges again.
    crawl: f32,
    meter: meter::Meter,
    clock: f32,
    /// Notes that are only being tried out.
    pub trial: Option<Trial>,
    /// Lanes have their colors even before their first note.
    awake: bool,
    /// Set in battles, with the ends of checkpoints.
    pub team: Option<Team>,
    pub marks: Vec<f64>,
    /// Animated: the glow of whoever leads, a lockout, and the cross on each knob.
    leads: f32,
    locked: f32,
    shut: [f32; 3],
}

/// How the record of one of two players looks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Team {
    pub who: usize,
    pub leads: bool,
    /// The other player is rewinding.
    pub locked: bool,
    /// How much of the streak that earns the rewind is there, 0 to 1.
    pub earned: f32,
}

/// The song that follows: its highway, the state of play in it and its own time.
pub type Ahead<'a> = (&'a Highway, &'a Session, f64);

/// Notes from a song time on are shown a little see-through, and appear one after the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trial {
    pub from: f64,
    /// Seconds since they were chosen.
    pub age: f32,
}

impl Trial {
    /// Size and strength of a note that is `ahead` seconds away.
    fn look(&self, ahead: f64) -> (f32, f32) {
        let k = ((self.age - 0.09 * ahead.max(0.0) as f32) / 0.24).clamp(0.0, 1.0);
        (0.3 + 0.7 * Ease::OutBack.at(k), 0.82 * k)
    }
}

impl Highway {
    pub fn new(chart: Arc<Compiled>) -> Self {
        let end = chart.tempo.beat(chart.end) as i32 + 16;
        let beats = (0..end).map(|b| chart.tempo.seconds(b * djc_core::PPQ)).collect();
        let scratches = scratch_runs(&chart);
        let mut before = vec![None; chart.notes.len()];
        scratches.iter().flat_map(|run| run.windows(2)).for_each(|w| before[w[1]] = Some(w[0]));
        Self {
            scratches,
            before,
            track: Track::new(&chart),
            cue_source: Default::default(),
            cue_due: None,
            pending_cues: None,
            beats,
            longest: chart.notes.iter().map(|n| n.end - n.start).fold(0.0, f64::max),
            chart,
            speed: 1.0,
            flipped: false,
            fx: Effects::default(),
            slide: [Spring::new(0.0, 7.0, 0.85); 3],
            press: [Spring::new(0.0, 14.0, 0.7); 3],
            tone: [Tone::of(LaneState::Waiting); 3],
            pull: Spring::new(0.0, 5.0, 0.7),
            pulled: None,
            glitter: 0.0,
            trail: VecDeque::new(),
            euphoria: 0.0,
            rewind: 0.0,
            hand: None,
            arming: [false; 3],
            ahead_of_play: 0.0,
            spinning_back: false,
            crawl: 0.0,
            meter: Default::default(),
            clock: 0.0,
            trial: None,
            awake: false,
            team: None,
            marks: vec![],
            leads: 0.0,
            locked: 0.0,
            shut: [0.0; 3],
        }
    }

    /// Recompute only when a user mix changes. The editor may still be
    /// rendering the stems, so keep that work off the display thread.
    pub fn mix_cues(&mut self, music: &Arc<djc_audio::Music>, background: bool) {
        if self.chart.free_fader.is_empty() {
            return;
        }
        if !self.cue_source.ptr_eq(&Arc::downgrade(music)) {
            self.cue_source = Arc::downgrade(music);
            self.pending_cues = None;
            // Wait for live edits to settle instead of starting a render per drag event.
            self.cue_due = background.then_some(self.clock + 0.1);
            if !background {
                self.track.hints = track::hints(&self.chart, Some(music));
            }
        }
        if self.cue_due.is_some_and(|due| self.clock >= due) {
            self.cue_due = None;
            let (tx, rx) = std::sync::mpsc::channel();
            let (chart, music) = (self.chart.clone(), music.clone());
            std::thread::spawn(move || {
                _ = tx.send(track::hints(&chart, Some(&music)));
            });
            self.pending_cues = Some(rx);
        }
        if let Some(rx) = &self.pending_cues
            && let Ok(hints) = rx.try_recv()
        {
            self.track.hints = hints;
            self.pending_cues = None;
        }
    }

    /// Lets the lanes run on into the next song, which begins at a time of this one.
    pub fn join(&mut self, next: &Self, at: f64) {
        self.track.join(&next.track, at);
        self.beats.retain(|&b| b < at - 1e-3);
        self.beats.extend(next.beats.iter().filter(|&&b| b >= 0.0).map(|b| b + at));
    }

    /// Light on a lane for a hit in the song that begins or ends right now.
    pub fn flash(&mut self, lane: Lane) {
        self.fx.hit(self.receptor(lane), self.knob_radius(lane), palette::vivid(lane));
        self.tone[lane.index()].pulse = 0.0;
    }

    /// Goes on with the animations of the highway that was shown before.
    pub fn take_over(&mut self, old: Self) {
        (self.fx, self.slide, self.press, self.tone, self.clock) = (old.fx, old.slide, old.press, old.tone, old.clock);
        self.trial = old.trial;
        self.awake = true;
    }

    /// Follows a jump to another part of the song without ending any animation.
    pub fn go_on(&mut self, session: &Session) {
        for lane in LANES {
            let (tone, state) = (&mut self.tone[lane.index()], session.lane_state(lane));
            *tone = Tone {
                pulse: tone.pulse,
                ..Tone::of(if state == LaneState::Cut { state } else { LaneState::Playing })
            };
        }
    }

    /// Sparks on every lane and light that runs up the record.
    pub fn cheer(&mut self) {
        for lane in LANES {
            let at = self.receptor(lane);
            self.fx.hit(at, self.knob_radius(lane), palette::vivid(lane));
            self.fx.arcs(at, 5, 300.0, palette::vivid(lane));
            self.tone[lane.index()].pulse = 0.0;
        }
    }

    /// Draws beat marks at least this far, for charts that end before the song does.
    pub fn beats_to(&mut self, seconds: f64) {
        let tempo = &self.chart.tempo;
        self.beats
            .extend((self.beats.len() as i32..=tempo.beat(seconds) as i32).map(|b| tempo.seconds(b * djc_core::PPQ)));
    }

    /// Settles all animations at once, after a jump to another part of the song.
    pub fn jump(&mut self, session: &Session) {
        self.fx = Effects::default();
        for lane in LANES {
            let i = lane.index();
            self.tone[i] = Tone::of(session.lane_state(lane));
            self.slide[i].snap((track::radius(lane, session.mix()) - track::radius(lane, FaderPos::Center)) * UNIT);
            self.press[i].snap(session.held(lane) as u8 as f32);
        }
        self.pull.snap(0.0);
    }

    fn angle(&self, t: f64, now: f64) -> f32 {
        PLAY_ANGLE + (t - now) as f32 * TURN_RATE * self.speed
    }

    /// Seconds of song visible ahead of the receptors.
    fn ahead(&self) -> f64 {
        ((FAR - PLAY_ANGLE) / (TURN_RATE * self.speed)) as f64
    }

    /// Converts between the canvas and the unmirrored picture, in both directions.
    fn mirrored(&self, at: Vec2) -> Vec2 {
        if self.flipped { vec2(1920.0 - at.x, at.y) } else { at }
    }

    /// Everything on the record is drawn with the buttons on the left. This mirrors it for flipped decks.
    fn facing(&self, c: &mut Canvas, draw: impl FnOnce(&mut Canvas)) {
        c.scope(|c| {
            if self.flipped {
                c.mirror();
            }
            draw(c);
        });
    }

    /// The song time and, if it is on one, the lane under a canvas position. For the editor.
    pub fn locate(&self, at: Vec2, now: f64) -> Option<(f64, Option<Lane>)> {
        let at = self.mirrored(at);
        let (r, angle) = camera::unproject(at).filter(|p| (camera::NEAR - 0.03..FAR).contains(&p.1))?;
        let time = now + ((angle - PLAY_ANGLE) / (TURN_RATE * self.speed)) as f64;
        let pos = self.chart.fader_at(time);
        // Where the crossfader is free, a lane can be anywhere in its slot.
        let away = |l: Lane| match self.chart.free_at(time) {
            Some(_) if l != Lane::Red => (notes::slot(l).0 - r).abs() - track::throw(l).abs() / 2.0 / UNIT,
            _ => (track::radius(l, pos) - r).abs(),
        };
        let lane = LANES.into_iter().min_by(|&a, &b| away(a).total_cmp(&away(b))).filter(|&l| away(l) < 0.066);
        Some((time, lane))
    }

    /// Where a lane is on the canvas at a song time, or `None` if that is out of sight.
    pub fn place(&self, lane: Lane, time: f64, now: f64) -> Option<Vec2> {
        let angle = self.angle(time, now);
        (NEAR - 0.02..FAR)
            .contains(&angle)
            .then(|| self.mirrored(camera::screen(track::radius(lane, self.chart.fader_at(time)), angle, 0.0)))
    }

    /// Draws a note that is not in the chart, such as the one a click would place.
    pub fn ghost(&self, c: &mut Canvas, note: &CompiledNote, now: f64, strength: f32) {
        self.facing(c, |c| {
            c.fade(strength);
            self.note(c, note, &NoteLook::new(note.phrase.is_some()), now);
        });
    }

    /// Outlines a stretch of a lane, for selections and phrases being drawn. A tap has no length.
    pub fn outline(&self, c: &mut Canvas, lane: Lane, from: f64, to: f64, now: f64, color: Color) {
        let r = track::radius(lane, self.chart.fader_at(from));
        let angles = (self.angle(from, now) - 0.0125, self.angle(to, now) + 0.0125);
        self.facing(c, |c| {
            draw::sector(
                c,
                r,
                angles,
                0.0,
                66.0,
                24.0,
                &Paint::from(color.fade(0.12)).stroke(4.0, color).glow(8.0, color.fade(0.4)),
            )
        });
    }

    pub fn outline_cue(&self, c: &mut Canvas, lane: Lane, span: (f64, f64), now: f64, color: Color) {
        let angles = (self.angle(span.0, now), self.angle(span.1, now));
        let paint = Paint::from(color.fade(0.25)).stroke(3.0, color);
        let r = track::radius(lane, FaderPos::Center) + track::throw(lane) / UNIT;
        self.facing(c, |c| draw::sector(c, r, angles, 0.0, 16.0, 6.0, &paint));
    }

    /// Outlines a zone where the crossfader is free.
    pub fn outline_mixing(&self, c: &mut Canvas, from: f64, to: f64, now: f64, color: Color) {
        let angles = (self.angle(from, now) - 0.004, self.angle(to, now) + 0.004);
        let paint = Paint::from(color.fade(0.12)).stroke(4.0, color).glow(8.0, color.fade(0.4));
        self.facing(c, |c| {
            for (r, half) in [Lane::Green, Lane::Blue].map(notes::slot) {
                draw::sector(c, r, angles, 0.0, half + 4.0, 44.0, &paint);
            }
        });
    }

    /// Draws a quick crossfade that is not in the chart, or outlines one that is.
    pub fn flick(&self, c: &mut Canvas, spike: &CompiledSpike, now: f64, outline: Option<Color>) {
        let at = along(self.angle(spike.time, now));
        for lane in LANES {
            let home = track::radius(lane, FaderPos::Center);
            let place = |pos| (home - track::radius(lane, pos)) * UNIT;
            let (from, to) = (place(spike.from), place(spike.pos));
            if from == to {
                continue;
            }
            let joint = Joint { at, from, to, lit: (false, false), spike: true, depth: SPIKE };
            let Some(beam) = joint.beam([0.0; 3], None) else { continue };
            let angles = [-1.0, 1.0].map(|k| self.angle(spike.time, now) + k * 1.6 * SPIKE / ALONG);
            let look = palette::beam(lane);
            let paint = match outline {
                Some(color) => paint_beam(Paint::from(color.scale(0.7)).glow(0.0, color.scale(0.6)), color),
                None => paint_beam(Paint::from(look.band).glow(0.0, look.light), look.core),
            };
            self.facing(c, |c| {
                draw::lane(c, home.into(), (angles[0].max(NEAR), angles[1].min(FAR)), false, &beam, &paint)
            });
        }
    }

    /// Canvas position of a receptor's knob.
    pub fn receptor(&self, lane: Lane) -> Vec2 {
        let r = track::radius(lane, FaderPos::Center) + self.slide[lane.index()].value / UNIT;
        camera::screen(r, PLAY_ANGLE, 0.01)
    }

    pub fn event(&mut self, e: &Event) {
        // Notes of a euphoria phrase flash white.
        let burning = self.euphoria > 0.5;
        let color = |i: usize| {
            if burning {
                palette::SPARK
            } else if self.chart.notes[i].phrase.is_some() {
                rgb(0xb4baff)
            } else {
                palette::vivid(self.chart.notes[i].lane)
            }
        };
        match *e {
            // The button arms a scratch. Give feedback on the actual stroke.
            Event::NoteHit { index, .. } if self.chart.notes[index].kind.dir().is_some() => {}
            Event::NoteHit { index, lane, .. } => {
                let (at, r) = (self.receptor(lane), self.knob_radius(lane));
                self.fx.hit(at, r, color(index));
                self.tone[lane.index()].pulse = 0.0;
            }
            Event::Freestyle { index, lane, .. } => {
                self.fx.tap(self.receptor(lane), self.knob_radius(lane), color(index));
                self.tone[lane.index()].pulse = 0.0;
            }
            Event::FreeFade { pos, .. } => {
                for lane in [Lane::Green, Lane::Blue].into_iter().filter(|&l| pos.lane_audible(l)) {
                    let color = if burning { palette::SPARK } else { palette::vivid(lane) };
                    let at = self.receptor(lane);
                    self.fx.tap(at, self.knob_radius(lane), color);
                    self.tone[lane.index()].pulse = 0.0;
                    if track::radius(lane, pos) != track::radius(lane, FaderPos::Center) {
                        self.fx.slide(at, away(lane), color);
                    }
                }
            }
            Event::Mixed { points, .. } if points > 0 => {
                for lane in [Lane::Green, Lane::Blue] {
                    let (at, color) = (self.receptor(lane), palette::vivid(lane));
                    self.fx.hit(at, self.knob_radius(lane), color);
                    self.fx.arcs(at, 5, 300.0, color);
                    self.tone[lane.index()].pulse = 0.0;
                }
            }
            Event::ScratchStep { lane, dir, .. } => {
                let tint = if burning { palette::SPARK } else { palette::vivid(lane) };
                self.fx.stroke(self.receptor(lane), self.knob_radius(lane), away(lane), dir, tint);
                self.tone[lane.index()].pulse = 0.0;
            }
            Event::FadeHit { index, .. } => {
                let lane = self.fade_lane(index);
                let color = if burning { palette::SPARK } else { palette::vivid(lane) };
                self.fx.slide(self.receptor(lane), away(lane), color);
            }
            Event::FadeMissed { index } => self.tone[self.fade_lane(index).index()].fault = 0.0,
            Event::SpikeHit { index, .. } => {
                for lane in self.spike_lanes(index) {
                    let color = if burning { palette::SPARK } else { palette::vivid(lane) };
                    self.fx.slide(self.receptor(lane), away(lane), color);
                    self.tone[lane.index()].pulse = 0.0;
                }
            }
            Event::SpikeMissed { index } => {
                self.spike_lanes(index).into_iter().for_each(|l| self.tone[l.index()].fault = 0.0)
            }
            Event::NoteMissed { lane, .. } | Event::Stray { lane } => self.tone[lane.index()].fault = 0.0,
            Event::EuphoriaStarted => {
                for lane in LANES {
                    let at = self.receptor(lane);
                    self.fx.hit(at, self.knob_radius(lane), rgb(0x90a0ff));
                    self.fx.arcs(at, 4, 320.0, rgb(0x90a0ff));
                }
            }
            _ => {}
        }
    }

    /// The lane that moves in a crossfade: the one whose side is entered or left.
    fn fade_lane(&self, index: usize) -> Lane {
        let fade = &self.chart.fader[index];
        let before = self.chart.fader_at(fade.time - 1e-3);
        if fade.pos == FaderPos::Right || (fade.pos == FaderPos::Center && before == FaderPos::Right) {
            Lane::Blue
        } else {
            Lane::Green
        }
    }

    /// The lanes that move in a quick crossfade.
    fn spike_lanes(&self, index: usize) -> Vec<Lane> {
        let s = &self.chart.spikes[index];
        LANES.into_iter().filter(|&l| track::radius(l, s.from) != track::radius(l, s.pos)).collect()
    }

    fn knob_radius(&self, lane: Lane) -> f32 {
        track::radius(lane, FaderPos::Center) + self.slide[lane.index()].value / UNIT
    }

    /// Called on input as well as on frames so even a flick that stops
    /// between two frames leaves a visible trace.
    pub fn platter(&mut self, session: &Session) {
        if let Some(dir) = session.platter_direction()
            && let Some(n) = crate::rub::scoring(session)
            && n.kind.dir().is_none_or(|d| d == ScratchDir::Any || d == dir)
        {
            let color = if self.euphoria > 0.5 { palette::SPARK } else { palette::vivid(n.lane) };
            self.fx.spray(self.knob_radius(n.lane), away(n.lane), dir, color);
            if matches!(n.kind, NoteKind::FreeScratch { .. }) {
                self.tone[n.lane.index()].pulse = 0.0;
            }
        }
    }

    pub fn update(&mut self, dt: f32, session: &Session) {
        self.clock += dt;
        self.fx.update(dt);
        for lane in LANES {
            let i = lane.index();
            let r = track::radius(lane, session.mix()) - track::radius(lane, FaderPos::Center);
            self.slide[i].target = r * UNIT;
            self.slide[i].tick(dt);
            self.press[i].target = session.held(lane) as u8 as f32;
            self.press[i].tick(dt);
            // Looks cut as well while the player's crossfader silences it.
            let state = match session.lane_state(lane) {
                LaneState::Waiting if self.awake => LaneState::Playing,
                state => state,
            };
            let silent = session.mix_lost() && !session.fader().lane_audible(lane);
            let state = if silent && state == LaneState::Playing { LaneState::Cut } else { state };
            let away = track::radius(lane, session.fader()) != track::radius(lane, self.chart.fader_at(session.time()));
            self.tone[i].update(dt, state, session.mix_lost() && (away || silent));
        }
        if let Some((zone, _)) = session.effect() {
            self.pulled = Some(zone);
        }
        // The dial is not mirrored, so the lanes have to follow the hand.
        self.pull.target = session.effect().map_or(0.0, |e| e.1) * if self.flipped { -1.0 } else { 1.0 };
        self.pull.tick(dt);
        self.platter(session);
        self.heat(dt, session);
        self.mixing(dt, session);
        let toward = |v: f32, on: bool, up: f32, down: f32| {
            if on { (v + dt / up).min(1.0) } else { (v - dt / down).max(0.0) }
        };
        self.euphoria = toward(self.euphoria, session.euphoria_active(), 0.5, 0.7);
        self.rewind = toward(self.rewind, self.spinning_back || session.replaying(), 0.15, 0.6);
        self.crawl -= dt;
        if self.crawl <= 0.0 && self.euphoria > 0.3 {
            self.crawl = 0.045;
            EDGES.iter().for_each(|e| self.fx.crawl(e.0, palette::SPARK));
        }
        if let Some(team) = self.team {
            (self.meter.second, self.meter.earned) = (team.who == 1, team.earned);
            self.leads = toward(self.leads, team.leads, 0.4, 0.4);
            self.locked = toward(self.locked, team.locked, 0.15, 0.3);
            self.shut = LANES.map(|l| {
                let shut = team.locked || self.lost(session, l, session.time());
                toward(self.shut[l.index()], shut, 0.12, 0.2)
            });
        }
        self.meter.update(dt, session);
    }

    /// The line of a lane at a radius, pulled aside by the effects dial. The knob stays where it is.
    fn line(&self, lane: Lane, r: f32, now: f64) -> Line {
        /// A tenth of the distance between two lanes.
        const PULL: f32 = 0.0135;
        let zone = self.pulled.and_then(|z| self.chart.effects.get(z)).filter(|z| z.lane.is_none_or(|l| l == lane));
        let bend = zone.map_or(Bend::default(), |z| {
            let to = self.angle(z.end, now).min(FAR);
            // The end of the zone pulls it straight.
            let room = ((to - PLAY_ANGLE) / 0.10).clamp(0.0, 1.0);
            // A larger radius is further to the left.
            Bend { by: -PULL * self.pull.value * room, heat: (self.pull.value.abs() * room).min(1.0), to }
        });
        Line { r, bend }
    }

    /// Whether the other player was first in the freestyle that a lane is in.
    fn lost(&self, session: &Session, lane: Lane, now: f64) -> bool {
        let inside = |a: f64, b: f64| (a..b).contains(&now);
        let zone = self.chart.free_fader.iter().position(|z| inside(z.0, z.1)).filter(|_| lane != Lane::Red);
        if zone.is_some_and(|i| session.is_taken(Freestyle::Fader, i)) {
            return true;
        }
        let from = self.chart.notes.partition_point(|n| n.start < now - self.longest - 1.0);
        let near = self.chart.notes[from..].iter().enumerate().take_while(|(_, n)| n.start <= now);
        near.filter(|(_, n)| n.lane == lane && inside(n.start, n.end))
            .any(|(i, n)| self.note_lost(session, i + from, n))
    }

    fn note_lost(&self, session: &Session, index: usize, n: &CompiledNote) -> bool {
        match n.kind {
            NoteKind::Freestyle { .. } => session.is_taken(Freestyle::Sampler, index),
            NoteKind::FreeScratch { .. } => session.is_taken(Freestyle::Scratch, index),
            _ => false,
        }
    }

    /// The scratch whose strip is being used up at the hit line, if the player is on it: the button is down and no
    /// stroke was left out. This does not wait for the first stroke, or the glow would come after the strip.
    fn riding(&self, session: &Session, lane: Lane) -> Option<&CompiledNote> {
        /// Seconds that the first stroke may take.
        const FIRST: f64 = 0.15;
        let pressed = session.held(lane) || self.arming[lane.index()];
        if !pressed || session.off_lane(lane) {
            return None;
        }
        let all = &self.chart.notes;
        let (t, seen) = (session.time(), session.time() + self.ahead_of_play);
        let from = all.partition_point(|n| n.start < seen - self.longest - 1.0);
        let near = all[from..].iter().enumerate().take_while(|(_, n)| n.start < seen + 1.0);
        let (i, n, before) =
            near.map(|(i, n)| (i + from, n)).filter(|(_, n)| n.lane == lane && n.end > seen).find_map(|(i, n)| {
                let before = self.before[i];
                let lead = (notes::overhang(n.kind) / (TURN_RATE * self.speed)) as f64;
                let contact = before.map_or(n.start - lead, |b| all[b].end.min(n.start));
                (n.kind.scratches() && contact <= seen).then_some((i, n, before))
            })?;
        if n.kind.dir().is_none() {
            return Some(n);
        }
        let done = &session.note(i).steps;
        let now = n.steps[1..done.len()].partition_point(|&s| s <= t);
        let kept = match (now.checked_sub(1), before) {
            (Some(last), _) => done[last],
            (None, Some(b)) => session.note(b).steps.last() == Some(&true),
            (None, None) => t < n.start + FIRST,
        };
        (done[now] || kept).then_some(n)
    }

    /// Lets a scratch glow from the moment its strip reaches the hit line, and more the faster the platter turns.
    fn heat(&mut self, dt: f32, session: &Session) {
        let speed = self.hand.unwrap_or_else(|| crate::rub::pace(session));
        for lane in [Lane::Green, Lane::Blue] {
            let on = self.riding(session, lane).filter(|_| !self.spinning_back);
            let speed = on.and_then(|n| match n.kind.dir() {
                // Nothing is judged in a free scratch, so only movement counts.
                None => (speed.abs() > 0.05).then_some(speed),
                // The hand goes back between two strokes in the same direction.
                Some(ScratchDir::Up) => Some(speed.max(0.0)),
                Some(ScratchDir::Down) => Some(speed.min(0.0)),
                Some(ScratchDir::Any) => Some(speed),
            });
            self.fx.rub(away(lane), speed, dt);
        }
    }

    /// Remembers the way of the crossfader where it is free, and lets the lanes that are heard glitter.
    fn mixing(&mut self, dt: f32, session: &Session) {
        let now = session.time();
        if self.trail.back().is_some_and(|t| now < t.0) {
            self.trail.clear();
        }
        self.trail.retain(|t| t.0 > now - 0.5);
        if session.free_fader().is_none() {
            return;
        }
        if self.trail.back().is_none_or(|t| now > t.0) {
            self.trail.push_back((now, [Lane::Green, Lane::Blue].map(|l| self.knob_radius(l))));
        }
        self.glitter -= dt;
        if self.glitter <= 0.0 {
            self.glitter = 0.024;
            for lane in [Lane::Green, Lane::Blue].into_iter().filter(|&l| session.lane_audible(l)) {
                let color = if self.euphoria > 0.5 { palette::SPARK } else { palette::vivid(lane) };
                self.fx.glitter(self.receptor(lane), color);
                if self.slide[lane.index()].value.abs() > 35.0 {
                    self.fx.glitter(self.receptor(lane), color);
                }
            }
        }
    }

    /// How dark the street behind should get, 0 to 1.
    pub fn shade(&self) -> f32 {
        self.euphoria.max(0.7 * self.rewind)
    }

    /// Fire on both edges of the record: euphoria's, or that of a rewind.
    fn fire(&self, c: &mut Canvas) {
        let ember = if self.spinning_back { 1.0 } else { 0.45 } * self.rewind * (1.0 - self.euphoria);
        for ((hot, cool), strength, way) in
            [(palette::FIRE, self.euphoria, 1.0), (palette::EMBER, ember, if self.spinning_back { -3.0 } else { 1.0 })]
        {
            if strength <= 0.0 {
                continue;
            }
            for (edge, out) in EDGES {
                const ROWS: i32 = 40;
                let rows = (0..=ROWS).map(|i| {
                    let a = NEAR - 0.02 + (FAR + 0.02 - NEAR) * i as f32 / ROWS as f32;
                    let side = |x: f32| (camera::point(edge + out * x, a, 0.0), vec2(x, a * 5.0));
                    let ends = if out > 0.0 { [side(1.0), side(-0.35)] } else { [side(-0.35), side(1.0)] };
                    (ends, camera::haze(a) * strength)
                });
                let paint = Paint { fill: djc_ui::Fill::Linear(hot, cool, 0.0), ..Default::default() };
                c.strip(ShapeKind::Flame, Vec2::ONE, 0.0, [self.clock * way, 1.0, 0.0, 0.0], &paint, rows);
            }
        }
    }

    /// With the `next` song, whose notes can come into view before this one is over.
    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, session: &Session, now: f64, next: Option<Ahead>) {
        self.facing(c, |c| self.draw_record(c, fonts, session, now, next));
    }

    fn draw_record(&self, c: &mut Canvas, fonts: &mut Fonts, session: &Session, now: f64, next: Option<Ahead>) {
        self.surface(c, now);
        self.fire(c);
        self.ticks(c, now);
        self.freestyles(c, session, now);
        if let Some((highway, session, now)) = next {
            highway.freestyles(c, session, now);
            highway.free_mixes(c, session, now);
        }
        self.free_mixes(c, session, now);
        self.lines(c, now);
        let team = self.team.map_or(Color::WHITE, |t| palette::TEAMS[t.who]);
        LANES.iter().for_each(|&l| notes::pocket(c, l, team, self.leads));
        let free = self.chart.free_at(now).is_some();
        if free && session.free_fader().is_some() {
            for lane in [Lane::Green, Lane::Blue] {
                let skin = Skin::new(lane, false, false).bleach(self.euphoria);
                notes::mix_glow(c, self.knob_radius(lane), skin, self.mix_light(lane, session));
            }
        }
        // Lanes whose knob is not where the chart wants it.
        let displaced =
            LANES.map(|l| !free && track::radius(l, session.mix()) != track::radius(l, self.chart.fader_at(now)));
        let wrong = |l: Lane| session.mix_lost() && displaced[l.index()];
        // Knobs of lanes that the other player has are out of the light.
        let dim = LANES.map(|l| if self.chart.resting(l, now) { 0.45 } else { 1.0 - 0.45 * self.locked });
        LANES.iter().for_each(|&l| {
            let i = l.index();
            c.scope(|c| {
                c.fade(dim[i]);
                notes::knob(c, l, self.slide[i].value, self.press[i].value, wrong(l));
            });
        });
        LANES.iter().for_each(|&l| self.lane(c, l, session, now, !displaced[l.index()]));
        LANES.iter().for_each(|&l| {
            let i = l.index();
            c.scope(|c| {
                c.fade(dim[i]);
                notes::led(c, l, self.slide[i].value, self.press[i].value.clamp(0.0, 1.0), wrong(l));
            });
            if self.shut[i] > 0.0 {
                notes::cap(c, l, self.slide[i].value, self.shut[i]);
            }
        });
        self.fx.draw_under(c);
        let mut zones = self.zones(session, now);
        self.notes(c, session, now);
        if let Some((highway, session, now)) = next {
            highway.notes(c, session, now);
            zones.extend(highway.zones(session, now));
        }
        for lane in [Lane::Green, Lane::Blue] {
            let color = if self.euphoria > 0.5 { palette::SPARK } else { palette::vivid(lane) };
            self.fx.draw_heat(c, self.knob_radius(lane), away(lane), color);
            self.fx.draw_contact(c, self.knob_radius(lane), away(lane), color);
        }
        zones.iter().for_each(|z| zones::arc(c, z));
        self.meter.draw(c, fonts, session);
        self.fx.draw(c, fonts);
    }

    /// The ends of checkpoints: a line across the record with an arrow on either side.
    fn lines(&self, c: &mut Canvas, now: f64) {
        for &mark in self.marks.iter().filter(|&&m| m > now - 1.0 && m < now + self.ahead()) {
            let a = self.angle(mark, now);
            if a < NEAR {
                continue;
            }
            let ends = TICKS.map(|r| camera::screen(r, a, 0.0));
            let strength = camera::haze(a);
            c.line(
                ends[0],
                ends[1],
                2.6,
                Paint::from(rgb(0xf4f4f4).fade(0.85 * strength)).glow(5.0, rgb(0xffffff).fade(0.25 * strength)),
            );
            for (r, way) in [(TICKS[0], -1.0), (TICKS[1], 1.0)] {
                draw::on_record(c, r + 0.05 * -way, a, 0.0, |c| {
                    c.rotate_at(Vec2::ZERO, way * std::f32::consts::FRAC_PI_2);
                    let size = djc_ui::Rect::centered(Vec2::ZERO, 26.0, 20.0);
                    c.shape(ShapeKind::Triangle, size, 0.0, [0.0; 4], Paint::from(rgb(0xffffff)));
                });
            }
        }
    }

    /// The angles between which effect zones change a lane.
    fn zones_on(&self, lane: Lane, now: f64) -> impl Iterator<Item = (f32, f32)> {
        let until = now + self.ahead();
        // A second longer, so that nothing changes on the way past the knobs.
        let seen = self
            .chart
            .effects
            .iter()
            .filter(move |z| z.end > now - 1.0 && z.start < until && z.lane.is_none_or(|l| l == lane));
        seen.map(move |z| (self.angle(z.start, now), self.angle(z.end, now)))
    }

    /// The effect zones in sight.
    fn zones(&self, session: &Session, now: f64) -> Vec<zones::View<'_>> {
        let playing = session.effect();
        let seen = self.chart.effects.iter().enumerate().filter(|(_, z)| z.end > now && z.start < now + self.ahead());
        seen.map(|(i, zone)| {
            let amount = playing.filter(|p| p.0 == i).map(|p| p.1);
            zones::View {
                zone,
                start: self.angle(zone.start, now),
                // The dial is not mirrored, so the notch has to follow the hand.
                amount: amount.unwrap_or(0.0) * if self.flipped { -1.0 } else { 1.0 },
                turned: amount.is_some() && session.effect_turned(),
                strength: ((zone.end - now) / 0.12).min(1.0) as f32,
                clock: self.clock,
            }
        })
        .collect()
    }

    fn surface(&self, c: &mut Canvas, now: f64) {
        let (r0, r1) = (4.70, 5.60);
        let rows = (0..=40).map(|i| {
            let a = NEAR - 0.012 + (FAR + 0.012 - NEAR) * i as f32 / 40.0;
            ([(camera::point(r1, a, 0.0), vec2(r1, a)), (camera::point(r0, a, 0.0), vec2(r0, a))], 1.0)
        });
        let turned = now * (TURN_RATE * self.speed) as f64;
        // Only the fraction of a dot is kept, for precision. The grooves do not repeat; they wrap after 64 radians.
        let dots = (turned * 160.0).rem_euclid(1.0) as f32 / 160.0;
        c.strip(
            ShapeKind::Vinyl,
            Vec2::ONE,
            0.0,
            [dots, turned.rem_euclid(64.0) as f32, 0.0, 0.0],
            &Paint::default(),
            rows,
        );
    }

    fn ticks(&self, c: &mut Canvas, now: f64) {
        let from = self.beats.partition_point(|&b| self.angle(b, now) < NEAR);
        for &b in self.beats[from..].iter().take_while(|&&b| b < now + self.ahead()) {
            let a = self.angle(b, now);
            for r in TICKS {
                draw::on_record(c, r, a, 0.0, |c| {
                    c.rect(
                        djc_ui::Rect::centered(Vec2::ZERO, 34.0, 4.6),
                        2.0,
                        Paint::horizontal(rgb(0xffffff), rgb(0xffffff).fade(0.15)).soft(1.2),
                    )
                });
            }
        }
    }

    /// The colors of a lane at an angle, and the angles where they change.
    fn colors(&self, lane: Lane, session: &Session, now: f64) -> Vec<(f32, palette::Beam)> {
        let tone = &self.tone[lane.index()];
        let own =
            palette::dull(lane).mix(palette::beam(lane), tone.life).mix(palette::EUPHORIA, self.euphoria * tone.life);
        let front = tone.started.map_or(f32::MIN, |s| PLAY_ANGLE + s * FRONT);
        let plain = |a: f32| if a < front { own } else { palette::SILVER };
        // (from here on, this color)
        let mut marks = vec![(f32::MIN, plain(f32::MIN))];
        let mut to = f32::MIN;
        let fill = |marks: &mut Vec<(f32, palette::Beam)>, from: f32, until: f32| {
            marks.push((from, plain(from)));
            if (from..until).contains(&front) {
                let mix = |k: f32| own.mix(palette::SILVER, k);
                marks.extend(
                    [(-0.006, 0.25), (-0.002, 0.5), (0.002, 0.75), (0.006, 1.0)]
                        .map(|(d, k): (f32, f32)| ((front + d).clamp(from, until), mix(k))),
                );
            }
        };
        for (i, &(a, b)) in self.chart.euphoria.iter().enumerate() {
            if !session.phrase_alive(i) || b < now - 1.0 || a > now + self.ahead() {
                continue;
            }
            let (start, end) = (self.angle(a, now), self.angle(b, now));
            fill(&mut marks, to, start - BLEND);
            const STEPS: i32 = 8;
            for k in 0..STEPS {
                let k = (k as f32 + 0.5) / STEPS as f32;
                marks.push((
                    start + BLEND * (2.0 * k - 1.0) - BLEND / STEPS as f32,
                    plain(start).mix(palette::WHITE, k),
                ));
            }
            marks.push((start + BLEND, palette::WHITE));
            for k in 0..STEPS {
                let k = (k as f32 + 0.5) / STEPS as f32;
                marks.push((end + BLEND * (2.0 * k - 1.0) - BLEND / STEPS as f32, palette::WHITE.mix(plain(end), k)));
            }
            to = end + BLEND;
        }
        fill(&mut marks, to, f32::MAX);
        if self.locked > 0.0 {
            marks.iter_mut().for_each(|m| m.1 = m.1.mix(palette::dull(lane).mix(palette::SILVER, 0.7), self.locked));
        }
        // The other player's turns.
        for &(a, b) in &self.chart.rests[lane.index()] {
            if b < now - 1.0 || a > now + self.ahead() {
                continue;
            }
            let (from, to) = (self.angle(a, now), self.angle(b, now));
            let after = marks[marks.partition_point(|m| m.0 <= to).max(1) - 1].1;
            marks.retain(|m| m.0 < from || m.0 > to);
            let at = marks.partition_point(|m| m.0 < from);
            marks.splice(at..at, [(from, palette::resting(lane)), (to, after)]);
        }
        marks
    }

    /// The steps, spikes and borders of a lane in sight, nearest first.
    fn joints(&self, lane: Lane, now: f64) -> (Vec<Joint>, Joint) {
        let place = |r: f32| (track::radius(lane, FaderPos::Center) - r) * UNIT;
        // A joint that has just passed still reaches into view.
        let window = (now - (DEPTH / ALONG / (TURN_RATE * self.speed)) as f64, now + self.ahead() + 0.2);
        let stretches = self.track.window(lane, window.0, window.1);
        let mut joints: Vec<Joint> = stretches
            .windows(2)
            .map(|w| Joint {
                at: along(self.angle(w[1].from, now)),
                from: place(w[0].radius),
                to: place(w[1].radius),
                lit: (w[0].lit, w[1].lit),
                spike: false,
                depth: DEPTH,
            })
            .collect();
        for f in self.track.flicks(lane, window.0, window.1) {
            let at = along(self.angle(f.time, now));
            let i = joints.partition_point(|j| j.at <= at);
            let lit = stretches.iter().any(|s| s.lit && (s.from..s.to).contains(&f.time));
            let mut spike =
                Joint { at, from: place(f.from), to: place(f.to), lit: (lit, lit), spike: true, depth: SPIKE };
            // The first or last one of a row is where the lane begins or ends to be heard.
            if let Some(border) = i.checked_sub(1).map(|i| &mut joints[i]).filter(|j| j.at == at && j.from == j.to) {
                spike.lit = border.lit;
                *border = spike;
                continue;
            }
            joints.insert(i, spike);
        }
        // Leave room between neighbours.
        for i in 1..joints.len() {
            let room = (joints[i].at - joints[i - 1].at) * 0.45;
            joints[i].depth = joints[i].depth.min(room);
            joints[i - 1].depth = joints[i - 1].depth.min(room);
        }
        let first = stretches.first().map_or((0.0, true), |s| (place(s.radius), s.lit));
        let still = Joint { at: 0.0, from: first.0, to: first.0, lit: (first.1, first.1), spike: false, depth: 0.0 };
        (joints, still)
    }

    /// `ends` when the lane runs into its knob, which it misses while the crossfader is elsewhere.
    fn lane(&self, c: &mut Canvas, lane: Lane, session: &Session, now: f64, ends: bool) {
        let tone = &self.tone[lane.index()];
        let home = self.line(lane, track::radius(lane, FaderPos::Center), now);
        let near = if ends && tone.life > 0.5 { PLAY_ANGLE } else { NEAR - 0.03 };
        let colors = self.colors(lane, session, now);
        let pulse = tone.pulse * FRONT * ALONG;
        let zones: Vec<(f32, f32)> = self.zones_on(lane, now).collect();
        // A piece of its own for every color, and for the inside of effect zones.
        let mut cuts = colors;
        for a in zones.iter().flat_map(|z| [z.0, z.1]) {
            let at = cuts.partition_point(|c| c.0 <= a);
            cuts.insert(at, (a, cuts[at.max(1) - 1].1));
        }
        // Every lane shakes in its own way.
        let shake = tone.shake(self.clock + 40.0 * lane.index() as f32);
        let (joints, still) = self.joints(lane, now);
        let list = if joints.is_empty() { std::slice::from_ref(&still) } else { &joints[..] };
        let angle = |v: f32| PLAY_ANGLE + v / ALONG;
        // Nothing of the lane is seen in a freestyle.
        let hidden: Vec<(f32, f32)> = if lane == Lane::Red {
            self.free(now).into_iter().map(|f| f.2).collect()
        } else {
            self.free_faders(now).collect()
        };
        let draw_lane = |c: &mut Canvas, part: (f32, f32), ends: bool, beam: &Beam, paint: &Paint| {
            let mut from = part.0;
            for &(a, b) in &hidden {
                if a > from {
                    draw::lane(c, home, (from, part.1.min(a)), ends && from == near, beam, paint);
                }
                from = from.max(b.min(part.1));
                if a <= part.0 && b >= part.1 {
                    return;
                }
            }
            if from < part.1 {
                draw::lane(c, home, (from, part.1), ends && from == near, beam, paint);
            }
        };
        let mut from = near;
        for (i, j) in list.iter().enumerate() {
            let to = list.get(i + 1).map_or(FAR, |n| angle((j.at + n.at) / 2.0).min(FAR));
            if to <= from {
                continue;
            }
            // Where the crossfader has cut it.
            let color = if tone.started.is_some() { palette::dim(lane) } else { rgb(0x3a3a3a) };
            for (lit, x, a, b) in [
                (j.lit.0, j.from, from, to.min(angle(j.at))),
                (j.lit.1, if j.spike { j.from } else { j.to }, from.max(angle(j.at)), to),
            ] {
                if !lit {
                    let beam = Beam { joint: [x, x, 0.0, 0.0], lit: (-ENDLESS, ENDLESS), shake, ..Default::default() };
                    draw_lane(c, (a, b), ends, &beam, &paint_beam(Paint::from(color), color));
                }
            }
            let beam = j.beam(shake, (pulse < 3000.0).then_some((pulse, 90.0)));
            let Some(beam) = beam else {
                from = to;
                continue;
            };
            for (k, &(start, look)) in cuts.iter().enumerate() {
                let end = cuts.get(k + 1).map_or(f32::MAX, |c| c.0);
                let part = (from.max(start), to.min(end));
                let zone = zones.iter().find(|z| z.0 <= part.0 && part.0 < z.1).map(|z| (along(z.0), along(z.1)));
                let paint = paint_beam(Paint::from(look.band).glow(0.0, look.light), look.core);
                draw_lane(c, part, ends && near == PLAY_ANGLE, &Beam { open: zone, ..beam }, &paint);
            }
            from = to;
        }
    }

    fn scratch_path(&self, lane: Lane, start: f64, end: f64, now: f64) -> notes::Path {
        let r = track::radius(lane, self.chart.fader_at(start));
        let mut path = notes::Path { start: r, bends: vec![], bend: self.line(lane, r, now).bend };
        let mut previous = r;
        let fades = &self.chart.fader;
        let from = fades.partition_point(|f| f.time <= start);
        for f in fades[from..].iter().take_while(|f| f.time < end) {
            let next = track::radius(lane, f.pos);
            if next != previous {
                path.bends.push((self.angle(f.time, now), next));
                previous = next;
            }
        }
        path
    }

    fn notes(&self, c: &mut Canvas, session: &Session, now: f64) {
        let all = &self.chart.notes;
        let from = all.partition_point(|n| n.start < now - self.longest - 1.0);
        let to = all.partition_point(|n| n.start < now + self.ahead());
        // Each run keeps its original geometry as its leading end is consumed.
        // Each symbol keeps its own timing and hit state.
        let mut strokes = Vec::new();
        for run in self.scratches.iter().take_while(|run| run[0] < to) {
            if run[run.len() - 1] < from {
                continue;
            }
            strokes.clear();
            let mut first = None;
            for &index in run {
                let n = &all[index];
                let state = session.note(index);
                let Some(dir) = n.kind.dir() else { continue };
                // The judge can still accept late input after the strip has
                // reached the needle. Only its unplayed length is visible.
                let passed = state.phase == Phase::Hit || n.end <= now;
                if dir == ScratchDir::Any || matches!(n.kind, NoteKind::SlowScratch { .. }) {
                    if !passed {
                        first.get_or_insert(index);
                    }
                    let angle = self.angle(n.start, now);
                    strokes.push(notes::Stroke { angle, dir, hit: passed, end: Some(self.angle(n.end, now)) });
                    continue;
                }
                for (interval, &done) in n.steps.windows(2).zip(&state.steps) {
                    let time = interval[0];
                    let hit = done || passed || interval[1] <= now;
                    if !hit {
                        first.get_or_insert(index);
                    }
                    strokes.push(notes::Stroke { angle: self.angle(time, now), dir, hit, end: None });
                }
            }
            let Some(index) = first else { continue };
            let n = &all[index];
            let path = self.scratch_path(n.lane, all[run[0]].start, all[run[run.len() - 1]].end, now);
            let missed = session.note(index).phase == Phase::Missed;
            let white = n.phrase.is_some_and(|p| session.phrase_alive(p));
            let skin = Skin::new(n.lane, white, missed).bleach(if missed { 0.0 } else { self.euphoria });
            let r = track::radius(n.lane, self.chart.fader_at(n.start));
            c.scope(|c| {
                if let Some(trial) = self.trial.filter(|t| n.start >= t.from - 1e-6) {
                    let (size, strength) = trial.look(n.start - now);
                    let at = camera::screen(r, self.angle(n.start, now).max(PLAY_ANGLE), 0.0);
                    c.scale_at(at, size, size).fade(strength);
                }
                c.fade(if missed { 0.55 } else { 1.0 });
                notes::scratch(c, &path, &strokes, skin);
            });
        }
        for (index, n) in all[from..to].iter().enumerate().map(|(i, n)| (i + from, n)).rev() {
            let state = session.note(index);
            if n.kind.is_free()
                || matches!(n.kind, NoteKind::Scratch { .. } | NoteKind::SlowScratch { .. })
                || state.phase == Phase::Hit
                || self.angle(n.end, now) < NEAR - 0.03
            {
                continue;
            }
            // A free scratch that belongs to the other player.
            if self.note_lost(session, index, n) {
                c.scope(|c| {
                    c.fade(0.35);
                    self.note(c, n, &NoteLook { white: false, phase: Phase::Missed }, now);
                });
                continue;
            }
            let look = NoteLook { white: n.phrase.is_some_and(|p| session.phrase_alive(p)), phase: state.phase };
            let Some(trial) = self.trial.filter(|t| n.start >= t.from - 1e-6) else {
                self.note(c, n, &look, now);
                continue;
            };
            let (size, strength) = trial.look(n.start - now);
            if strength > 0.0 {
                let r = track::radius(n.lane, self.chart.fader_at(n.start));
                let at = camera::screen(r, self.angle(n.start, now).max(PLAY_ANGLE), 0.0);
                c.scope(|c| {
                    c.scale_at(at, size, size).fade(strength);
                    self.note(c, n, &look, now);
                });
            }
        }
    }

    /// The freestyles in sight. They lie under the knobs and go on behind them. The discs cut one up for the samples in
    /// it, but as long as the pieces touch, it is one: its first and last note, and the angles.
    fn free(&self, now: f64) -> Vec<(usize, usize, (f32, f32))> {
        let all = &self.chart.notes;
        let mut runs: Vec<(usize, usize)> = vec![];
        for (i, n) in all.iter().enumerate().filter(|(_, n)| n.kind.is_free()) {
            let touches = runs.last().is_some_and(|run| n.start - all[run.1].end < 1e-3);
            if !touches && n.start >= now + self.ahead() {
                break;
            }
            match runs.last_mut().filter(|_| touches) {
                Some(run) => run.1 = i,
                None => runs.push((i, i)),
            }
        }
        let runs = runs.into_iter().map(|(a, b)| (a, b, (self.angle(all[a].start, now), self.angle(all[b].end, now))));
        runs.filter(|run| run.2.1 > NEAR - 0.03).collect()
    }

    fn freestyles(&self, c: &mut Canvas, session: &Session, now: f64) {
        for (first, last, angles) in self.free(now) {
            // Lights up with every tap.
            let n = &self.chart.notes[first];
            let lost = (first..=last).any(|i| self.note_lost(session, i, &self.chart.notes[i]));
            let playing = !lost && angles.0 <= PLAY_ANGLE && angles.1 > PLAY_ANGLE && session.time() > n.start - 0.2;
            let lit = if playing { (-5.0 * self.tone[n.lane.index()].pulse).exp() } else { 0.0 };
            let skin = Skin::new(n.lane, false, false).bleach(self.euphoria);
            let shown = self.trial.filter(|t| n.start >= t.from - 1e-6).map_or(1.0, |t| t.look(n.start - now).1);
            c.scope(|c| {
                c.fade(if lost { 0.35 } else { shown });
                let r = track::radius(n.lane, FaderPos::Center);
                notes::freestyle(c, self.line(n.lane, r, now), angles, skin, lit);
            });
        }
    }

    /// The zones in sight where the crossfader is free.
    fn free_faders(&self, now: f64) -> impl Iterator<Item = (f32, f32)> {
        let seen = self.chart.free_fader.iter().take_while(move |z| z.0 < now + self.ahead());
        seen.map(move |z| (self.angle(z.0, now), self.angle(z.1, now))).filter(|z| z.1 > NEAR - 0.03)
    }

    fn mix_light(&self, lane: Lane, session: &Session) -> f32 {
        if !session.lane_audible(lane) {
            return 0.0;
        }
        0.55 + 0.45 * (-5.0 * self.tone[lane.index()].pulse).exp()
    }

    fn free_mixes(&self, c: &mut Canvas, session: &Session, now: f64) {
        for angles in self.free_faders(now) {
            let playing = angles.0 <= PLAY_ANGLE && angles.1 > PLAY_ANGLE && session.free_fader().is_some();
            let shown = self.trial.map_or(1.0, |t| t.look(((angles.0 - PLAY_ANGLE) / TURN_RATE / self.speed) as f64).1);
            let lost = playing && self.lost(session, Lane::Green, now);
            let playing = playing && !lost;
            c.scope(|c| {
                c.fade(if lost { 0.35 } else { shown });
                for lane in [Lane::Green, Lane::Blue] {
                    let skin = Skin::new(lane, false, false).bleach(self.euphoria);
                    let lit = if playing { self.mix_light(lane, session) } else { 0.0 };
                    notes::mixing(c, lane, angles, skin, lit);
                    let selected = if playing {
                        (self.slide[lane.index()].value / track::throw(lane)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let hints = self.track.hints.iter().filter(|h| h.lane == lane && h.from < now + self.ahead());
                    for h in hints {
                        let at = (self.angle(h.from, now).max(angles.0), self.angle(h.to, now).min(angles.1));
                        // Behind the knobs is what the player made of it.
                        notes::stripe(c, lane, (at.0.max(PLAY_ANGLE), at.1), skin, selected);
                    }
                }
                if angles.0 < PLAY_ANGLE {
                    self.draw_trail(c, angles, now);
                }
            });
        }
    }

    /// The way the crossfader took, behind the knobs.
    fn draw_trail(&self, c: &mut Canvas, zone: (f32, f32), now: f64) {
        for (k, lane) in [Lane::Green, Lane::Blue].into_iter().enumerate() {
            let look = palette::beam(lane).mix(palette::EUPHORIA, self.euphoria);
            // One curved mesh per layer avoids bright dots where line segments
            // overlap, even at high refresh rates or partway through a slide.
            let ribbon = |c: &mut Canvas, half: f32, paint: Paint| {
                let width = half + paint.soft + paint.glow.0 + 2.0;
                let rows = self.trail.iter().filter_map(|&(time, radii)| {
                    let a = self.angle(time, now);
                    if a < zone.0.max(NEAR - 0.02) || a > zone.1.min(PLAY_ANGLE) {
                        return None;
                    }
                    let edge = |x| (camera::point(radii[k] - x / UNIT, a, 0.002), vec2(x, along(a)));
                    Some(([edge(-width), edge(width)], camera::haze(a)))
                });
                c.strip(ShapeKind::Rect, vec2(half, ALONG), 0.0, [0.0; 4], &paint, rows);
            };
            // The dark wake spans the ring. Only its two edges emit light.
            ribbon(
                c,
                48.0,
                Paint::from(rgb(0x010205).fade(0.94)).stroke(4.2, look.core).glow(14.0, look.band.fade(0.85)),
            );
            ribbon(c, 48.0, Paint::none().stroke(9.0, look.band.fade(0.34)).soft(7.0).additive());
        }
    }

    fn note(&self, c: &mut Canvas, n: &CompiledNote, look: &NoteLook, now: f64) {
        let active = look.phase == Phase::Active;
        let missed = look.phase == Phase::Missed;
        let skin = Skin::new(n.lane, look.white, missed).bleach(if missed { 0.0 } else { self.euphoria });
        let (mut a, b) = (self.angle(n.start, now), self.angle(n.end, now));
        let r = self.line(n.lane, track::radius(n.lane, self.chart.fader_at(n.start)), now);
        c.scope(|c| {
            c.fade(if missed { 0.55 } else { 1.0 });
            if let Some(dir) = n.kind.dir() {
                // A single proposed note in the editor has no neighbors yet.
                if n.end <= now {
                    return;
                }
                let path = self.scratch_path(n.lane, n.start, n.end, now);
                let steps = if dir == ScratchDir::Any || matches!(n.kind, NoteKind::SlowScratch { .. }) {
                    vec![notes::Stroke { angle: a, dir, hit: false, end: Some(b) }]
                } else {
                    n.steps[..n.steps.len() - 1]
                        .iter()
                        .map(|&t| notes::Stroke { angle: self.angle(t, now), dir, hit: false, end: None })
                        .collect()
                };
                return notes::scratch(c, &path, &steps, skin);
            }
            // While played, the head waits on the receptor.
            if active {
                a = PLAY_ANGLE;
            }
            match n.kind {
                NoteKind::Freestyle { .. } => notes::freestyle(c, r, (a, b), skin, 0.0),
                NoteKind::Hold { .. } => notes::hold(c, r, (a, b), skin, active),
                NoteKind::FreeScratch { .. } => {
                    let lit = if active { (-5.0 * self.tone[n.lane.index()].pulse).exp() } else { 0.0 };
                    notes::free_scratch(c, r, (a, b), skin, active, lit);
                }
                _ => notes::gem(c, r, a, skin),
            }
        });
    }
}

/// DJ Hero uses touching strokes. DJ Hero 2 also leaves an eighth of a
/// beat between short arrows. Join by chart time, independent of scroll speed.
fn scratch_runs(chart: &Compiled) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut previous: [Option<usize>; 3] = [None; 3];
    for (i, n) in chart.notes.iter().enumerate() {
        let last = &mut previous[n.lane.index()];
        let Some(dir) = n.kind.dir() else {
            *last = None;
            continue;
        };
        if let Some(run) = *last {
            let prev = &chart.notes[*runs[run].last().unwrap()];
            let gap = chart.tempo.beat(n.start) - chart.tempo.beat(prev.end);
            let same_kind = (dir == ScratchDir::Any) == (prev.kind.dir() == Some(ScratchDir::Any));
            if same_kind && gap <= 0.125 + 1e-6 {
                runs[run].push(i);
                continue;
            }
        }
        *last = Some(runs.len());
        runs.push(vec![i]);
    }
    runs
}

/// How far along a note is, and whether its phrase still burns.
struct NoteLook {
    white: bool,
    phase: Phase,
}

impl NoteLook {
    fn new(white: bool) -> Self {
        Self { white, phase: Phase::Pending }
    }
}

/// The side of the record a lane is on: -1 left, 1 right.
fn away(lane: Lane) -> f32 {
    if lane == Lane::Green { -1.0 } else { 1.0 }
}

fn paint_beam(p: Paint, core: djc_ui::Color) -> Paint {
    let djc_ui::Fill::Solid(band) = p.fill else { return p };
    Paint { fill: djc_ui::Fill::Linear(band, core, 0.0), ..p }
}

/// Half the length of a step along the lane.
const DEPTH: f32 = 38.0;
/// The same for a spike. Measured against the width of the lane in footage of the original.
const SPIKE: f32 = 32.0;
/// Further along than anything in sight.
const ENDLESS: f32 = 1e6;

/// Where a lane steps sideways, spikes or stops being heard. In local units, across from its middle place.
#[derive(Clone, Copy, Debug)]
struct Joint {
    at: f32,
    from: f32,
    to: f32,
    /// Heard before and after.
    lit: (bool, bool),
    spike: bool,
    depth: f32,
}

impl Joint {
    /// The part of the lane around it that is heard.
    fn beam(&self, shake: [f32; 3], pulse: Option<(f32, f32)>) -> Option<Beam> {
        const ROUND: f32 = 10.4 * 1.6;
        let moves = self.from != self.to;
        let lit = match self.lit {
            (true, true) => (-ENDLESS, ENDLESS),
            // Only the foot of a spike.
            (false, false) if self.spike => (self.at, self.at),
            (false, false) => return None,
            (true, false) if self.spike => (-ENDLESS, self.at + self.depth - ROUND),
            (false, true) if self.spike => (self.at - self.depth + ROUND, ENDLESS),
            // A step belongs to the side that is heard. Otherwise it ends round.
            (true, false) => (-ENDLESS, if moves { self.at } else { self.at - ROUND }),
            (false, true) => (if moves { self.at } else { self.at + ROUND }, ENDLESS),
        };
        let depth = if moves { self.depth } else { 0.0 };
        Some(Beam {
            joint: [self.from, self.to, self.at, depth],
            spike: self.spike,
            lit,
            pulse,
            open: None,
            outline: true,
            shake,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freestyle_trails_follow_the_knobs_and_stop_at_the_zone_boundary() {
        use djc_core::{Action, Chart, Input, PPQ, Rules, Span, TempoMap};
        let chart = Chart { free_fader: vec![Span { tick: 0, len: 4 * PPQ }], ..Default::default() };
        let compiled = chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
        let mut h = Highway::new(Arc::new(compiled));
        let mut session = Session::new(h.chart.clone(), Rules::default());
        session.input(Input { time: 0.0, action: Action::Fader(FaderPos::Left) });
        for i in 1..=18 {
            session.advance(i as f64 / 60.0);
            h.update(1.0 / 60.0, &session);
        }
        let mut c = Canvas::new(vec2(1920.0, 1200.0));
        let zone = h.free_faders(session.time()).next().unwrap();
        h.draw_trail(&mut c, zone, session.time());
        assert_eq!(c.shapes.len(), 4);
        assert!(h.trail.back().unwrap().1[0] > h.trail.front().unwrap().1[0]);
        assert!(c.vertices.iter().all(|v| v.pos.iter().all(|a| a.is_finite())));
        session.advance(2.6);
        h.update(0.016, &session);
        assert!(h.trail.is_empty());
    }

    #[test]
    fn scratch_art_stops_at_the_hit_line_even_during_late_input() {
        use djc_core::{Action, Chart, Input, Note, PPQ, Rules, TempoMap};
        let len = PPQ;
        for kind in [
            NoteKind::Scratch { len, step: len, dir: ScratchDir::Up },
            NoteKind::Scratch { len, step: PPQ / 4, dir: ScratchDir::Any },
            NoteKind::SlowScratch { len, dir: ScratchDir::Down },
            NoteKind::FreeScratch { len },
        ] {
            let chart = Chart { notes: vec![Note { tick: 0, lane: Lane::Blue, kind }], ..Default::default() };
            let mut h = Highway::new(Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap()));
            h.speed = 1.85;
            for held in [false, true] {
                let mut session = Session::new(h.chart.clone(), Rules::default());
                if held {
                    session.input(Input { time: 0.0, action: Action::Down(Lane::Blue) });
                }
                for frame in 0..=65 {
                    let t = frame as f64 / 120.0;
                    session.advance(t);
                    let mut c = Canvas::new(vec2(1920.0, 1200.0));
                    h.notes(&mut c, &session, t);
                    assert_eq!(c.vertices.is_empty(), t >= 0.5, "{kind:?} at {t}");
                    for v in &c.vertices {
                        let [x, y, w] = v.pos;
                        let (_, angle) = camera::unproject(vec2(x / w, y / w)).unwrap();
                        // The strip mesh includes transparent padding for the
                        // shader's glow. No part of the solid face may pass.
                        let shape = &c.shapes[v.shape as usize];
                        let pad = shape.params[1] + shape.params[2] + 2.0;
                        assert!((PLAY_ANGLE - angle) * ALONG <= pad + 0.1, "{kind:?} at {t}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_scratch_glows_from_contact_until_a_stroke_is_left_out() {
        use djc_core::{Action, Chart, Input, Note, PPQ, Rules, TempoMap};
        // 120 BPM: a strip from 1 s with four strokes of 0.125 s, then a run of four arrows from 2 s.
        let any = NoteKind::Scratch { len: PPQ, step: PPQ / 4, dir: ScratchDir::Any };
        let arrow = NoteKind::Scratch { len: PPQ / 4, step: PPQ / 4, dir: ScratchDir::Up };
        let mut notes = vec![Note { tick: 2 * PPQ, lane: Lane::Blue, kind: any }];
        notes.extend((0..4).map(|i| Note { tick: 4 * PPQ + i * PPQ / 4, lane: Lane::Blue, kind: arrow }));
        let chart = Chart { notes, ..Default::default() }.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
        let mut h = Highway::new(Arc::new(chart));
        let glows = |h: &Highway, inputs: &[(f64, Action)], t: f64| {
            let mut s = Session::new(h.chart.clone(), Rules::default());
            inputs.iter().for_each(|&(time, action)| s.input(Input { time, action }));
            s.advance(t);
            assert!(h.riding(&s, Lane::Green).is_none());
            h.riding(&s, Lane::Blue).is_some()
        };
        let down = |t| (t, Action::Down(Lane::Blue));
        let rub = |t| (t, Action::Motion(4));
        // The end of the strip is drawn at the hit line from here on.
        let contact = 1.0 - (notes::overhang(any) / TURN_RATE) as f64;
        assert!((0.93..0.96).contains(&contact));
        assert!(!glows(&h, &[down(0.7)], contact - 0.002));
        assert!(glows(&h, &[down(0.7)], contact + 0.002), "at once, before any stroke");
        assert!(!glows(&h, &[], 1.02), "without the button");
        assert!(glows(&h, &[down(0.7)], 1.10) && !glows(&h, &[down(0.7)], 1.16), "only held");
        assert!(glows(&h, &[down(0.7), rub(1.03)], 1.20), "the second stroke can still come");
        assert!(!glows(&h, &[down(0.7), rub(1.03)], 1.27), "a stroke was left out");
        assert!(!glows(&h, &[down(0.7), rub(1.03), rub(1.15), rub(1.28), rub(1.4)], 1.51), "it is over");
        // Holding the button through a run of arrows is not enough.
        assert!(glows(&h, &[down(1.8)], 2.05) && !glows(&h, &[down(1.8)], 2.14));
        assert!(glows(&h, &[down(1.8), rub(2.03)], 2.14));
        assert!(!glows(&h, &[down(1.8), rub(2.03)], 2.27));
        // The bot is known to press in time, and a frame is seen later than it is judged.
        h.arming[Lane::Blue.index()] = true;
        assert!(glows(&h, &[], contact + 0.002));
        h.ahead_of_play = 0.02;
        assert!(glows(&h, &[], contact - 0.018));
    }

    #[test]
    fn a_single_checkpoint_does_not_cut_a_bidirectional_strip_short() {
        use djc_core::{Action, Chart, Input, Note, PPQ, Rules, TempoMap};
        let len = PPQ / 2;
        let chart = Chart {
            notes: vec![Note {
                tick: 0,
                lane: Lane::Blue,
                kind: NoteKind::Scratch { len, step: len, dir: ScratchDir::Any },
            }],
            ..Default::default()
        };
        let compiled = chart.compile(&TempoMap::constant(135.0, 0.0)).unwrap();
        let mut h = Highway::new(Arc::new(compiled));
        h.speed = 1.85;
        let mut session = Session::new(h.chart.clone(), Rules::default());
        let render = |s: &Session| {
            let mut c = Canvas::new(vec2(1920.0, 1200.0));
            h.notes(&mut c, s, s.time());
            c.shapes.len()
        };
        session.input(Input { time: 0.0, action: Action::Down(Lane::Blue) });
        session.input(Input { time: 0.04, action: Action::Motion(4) });
        session.advance(0.08);
        assert_eq!(session.note(0).steps, [true]);
        let partial = render(&session);
        assert!(partial > 0);
        session.advance(0.18);
        assert!(render(&session) < partial);
        session.advance(0.23);
        assert_eq!(render(&session), 0);
    }

    #[test]
    fn connected_scratch_runs_follow_fader_changes_and_preserve_separate_hits() {
        use djc_core::{Chart, FaderChange, Note, PPQ, Rules, TempoMap};
        let len = PPQ / 8;
        let arrow = |tick, lane, dir| Note { tick, lane, kind: NoteKind::Scratch { len, step: len, dir } };
        let mut chart = Chart::default();
        // Six short strokes lead directly into a sustain with two elbows.
        for i in 0..6 {
            chart.notes.push(arrow(i * len, Lane::Green, if i % 2 == 0 { ScratchDir::Down } else { ScratchDir::Up }));
        }
        chart.notes.push(Note {
            tick: 6 * len,
            lane: Lane::Green,
            kind: NoteKind::SlowScratch { len: PPQ, dir: ScratchDir::Down },
        });
        for (i, pos) in [(8, FaderPos::Left), (12, FaderPos::Center), (16, FaderPos::Right), (18, FaderPos::Center)] {
            chart.fader.push(FaderChange { tick: i * len, pos });
        }
        // An eighth-beat gap and a tap on another lane do not break a strip.
        chart.notes.extend([
            arrow(16 * len, Lane::Blue, ScratchDir::Down),
            Note { tick: 17 * len, lane: Lane::Red, kind: NoteKind::Tap },
            arrow(18 * len, Lane::Blue, ScratchDir::Up),
            arrow(20 * len, Lane::Blue, ScratchDir::Down),
            arrow(23 * len, Lane::Blue, ScratchDir::Up),
            arrow(24 * len, Lane::Blue, ScratchDir::Any),
        ]);
        let compiled = chart.compile(&TempoMap::constant(95.0, 0.0)).unwrap();
        let h = Highway::new(Arc::new(compiled));
        assert_eq!(h.scratches, [vec![0, 1, 2, 3, 4, 5, 6], vec![7, 9, 10], vec![11], vec![12]]);
        let path = |a: usize, b: usize| {
            h.scratch_path(h.chart.notes[a].lane, h.chart.notes[a].start, h.chart.notes[b].end, 0.0)
        };
        let green = path(0, 6);
        assert_eq!(green.bends.len(), 2);
        assert_ne!(green.start, green.bends[0].1);
        assert_eq!(green.start, green.bends[1].1);
        assert_eq!(path(7, 10).bends.len(), 1);
        let mut session = Session::new(h.chart.clone(), Rules::default());
        for input in djc_core::perfect_run(&h.chart) {
            session.input(input);
        }
        session.advance(h.chart.end + 1.0);
        for run in &h.scratches {
            for &index in run {
                assert_eq!(session.note(index).phase, Phase::Hit);
            }
        }
    }

    #[test]
    fn scratch_arrows_fit_their_spacing_and_stay_cleared_after_release() {
        use djc_core::{Action, Chart, Input, Note, PPQ, Rules, ScratchDir, TempoMap};
        let len = PPQ / 8;
        let notes = (0..5)
            .map(|i| {
                let dir = if i % 2 == 0 { ScratchDir::Up } else { ScratchDir::Down };
                Note { tick: i * len, lane: Lane::Blue, kind: NoteKind::Scratch { len, step: len, dir } }
            })
            .collect();
        let chart = Chart { notes, ..Default::default() }.compile(&TempoMap::constant(135.0, 0.0)).unwrap();
        let h = Highway::new(Arc::new(chart));
        let mut session = Session::new(h.chart.clone(), Rules::default());
        assert_eq!(h.scratches, [vec![0, 1, 2, 3, 4]]);
        let render = |s: &Session| {
            let mut c = Canvas::new(vec2(1920.0, 1200.0));
            h.notes(&mut c, s, s.time());
            c.shapes.len()
        };
        session.input(Input { time: 0.0, action: Action::Down(Lane::Blue) });
        session.advance(0.01);
        let before = render(&session);
        session.input(Input { time: 0.015, action: Action::Motion(3) });
        let cleared = render(&session);
        assert!(cleared > 0 && cleared < before);
        session.input(Input { time: 0.04, action: Action::Up(Lane::Blue) });
        assert_eq!(session.note(0).phase, Phase::Pending);
        assert_eq!(render(&session), cleared);
    }

    #[test]
    fn a_flipped_highway_is_a_mirror_image() {
        let chart = djc_core::Chart::default().compile(&djc_core::TempoMap::constant(120.0, 0.0)).unwrap();
        let mut h = Highway::new(Arc::new(chart));
        let places = |h: &Highway| LANES.map(|l| h.place(l, 0.5, 0.0).unwrap());
        let plain = places(&h);
        h.flipped = true;
        for (lane, (a, b)) in LANES.into_iter().zip(plain.into_iter().zip(places(&h))) {
            assert!((a.x + b.x - 1920.0).abs() < 0.01 && a.y == b.y);
            assert_eq!(h.locate(b, 0.0).unwrap().1, Some(lane), "the pointer finds what is shown there");
        }
    }

    #[test]
    fn joints_leave_each_other_room() {
        use djc_core::{Chart, FaderChange, PPQ, TempoMap};
        let f = |tick, pos| FaderChange { tick, pos };
        let chart = Chart {
            fader: vec![f(PPQ, FaderPos::Right), f(2 * PPQ, FaderPos::Center)],
            spikes: (0..4).map(|i| f(3 * PPQ + i * PPQ / 8, FaderPos::Right).into()).collect(),
            ..Default::default()
        };
        let h = Highway::new(Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap()));
        let (joints, _) = h.joints(Lane::Blue, 0.0);
        assert_eq!(joints.iter().map(|j| j.spike).collect::<Vec<_>>(), [false, false, true, true, true, true]);
        assert_eq!(joints[0].depth, DEPTH);
        assert!(joints.windows(2).all(|w| w[0].at + w[0].depth < w[1].at - w[1].depth));
        // Green only falls silent, so nothing of it sticks out.
        let (joints, _) = h.joints(Lane::Green, 0.0);
        assert_eq!(joints.len(), 2);
        assert!(joints.iter().all(|j| j.from == j.to));
    }

    #[test]
    fn a_lane_begins_to_be_heard_with_the_first_spike_of_a_row() {
        use djc_core::{Chart, FaderChange, PPQ, Spike, TempoMap};
        let f = |tick, pos| FaderChange { tick, pos };
        let side = |i: i32| if i % 2 == 0 { FaderPos::Right } else { FaderPos::Left };
        let chart = Chart {
            fader: vec![f(PPQ, FaderPos::Left), f(2 * PPQ, FaderPos::Center), f(3 * PPQ, FaderPos::Right)],
            spikes: (0..4).map(|i| Spike { tick: (8 + i) * PPQ / 4, pos: side(i), len: PPQ / 4 }).collect(),
            ..Default::default()
        };
        let h = Highway::new(Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap()));
        let look = |lane| h.joints(lane, 0.0).0.iter().map(|j| (j.spike, j.lit)).collect::<Vec<_>>();
        let on = (true, true);
        assert_eq!(look(Lane::Blue), [(false, (true, false)), (true, (false, true)), (true, on), (false, on)]);
        assert_eq!(look(Lane::Green), [(false, on), (false, on), (true, on), (true, on), (false, (true, false))]);
        assert!(h.joints(Lane::Blue, 0.0).0.iter().filter(|j| j.spike).all(|j| j.depth == SPIKE));
    }

    #[test]
    fn a_track_lights_up_behind_its_first_hit() {
        let mut t = Tone::of(LaneState::Waiting);
        t.update(1.0, LaneState::Waiting, false);
        assert!(t.started.is_none());
        t.update(0.1, LaneState::Playing, false);
        t.update(0.1, LaneState::Playing, false);
        assert_eq!((t.started, t.life), (Some(0.1), 1.0));
        t.update(0.2, LaneState::Cut, false);
        assert_eq!(t.life, 0.0);
        t.update(0.25, LaneState::Playing, false);
        assert_eq!(t.life, 0.5);
    }
}
