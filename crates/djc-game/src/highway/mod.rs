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
use djc_core::{Compiled, CompiledNote, CompiledSpike, Event, FaderPos, Lane, LaneState, NoteKind, Phase, Session};
use djc_ui::anim::{Ease, Spring};
use djc_ui::{Beam, Canvas, Color, Fonts, Paint, ShapeKind, Vec2, rgb, vec2};
use draw::{ALONG, along};
use effects::{Dice, Effects};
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
    /// Seconds until a scratch emits more arrows.
    spray: f32,
    glitter: f32,
    /// Where the knobs of green and blue were lately, where the crossfader is free. By song time.
    trail: VecDeque<(f64, [f32; 2])>,
    /// How far everything is bathed in euphoria, 0 to 1, and how far in a rewind.
    euphoria: f32,
    rewind: f32,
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
}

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
        Self {
            track: Track::new(&chart),
            beats,
            longest: chart.notes.iter().map(|n| n.end - n.start).fold(0.0, f64::max),
            chart,
            speed: 1.0,
            flipped: false,
            fx: Effects::default(),
            slide: [Spring::new(0.0, 7.0, 0.85); 3],
            press: [Spring::new(0.0, 14.0, 0.7); 3],
            tone: [Tone::of(LaneState::Waiting); 3],
            spray: 0.0,
            glitter: 0.0,
            trail: VecDeque::new(),
            euphoria: 0.0,
            rewind: 0.0,
            spinning_back: false,
            crawl: 0.0,
            meter: Default::default(),
            clock: 0.0,
            trial: None,
            awake: false,
        }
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
    pub fn ghost(&self, c: &mut Canvas, fonts: &mut Fonts, note: &CompiledNote, now: f64, strength: f32) {
        self.facing(c, |c| {
            c.fade(strength);
            self.note(c, fonts, note, &NoteLook::new(note.phrase.is_some()), now);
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
            let joint = Joint { at, from, to, lit: (false, false), spike: true, depth: DEPTH };
            let Some(beam) = joint.beam([0.0; 3], None) else { continue };
            let angles = [-1.0, 1.0].map(|k| self.angle(spike.time, now) + k * 1.6 * DEPTH / ALONG);
            let look = palette::beam(lane);
            let paint = match outline {
                Some(color) => paint_beam(Paint::from(color.scale(0.7)).glow(0.0, color.scale(0.6)), color),
                None => paint_beam(Paint::from(look.band).glow(0.0, look.light), look.core),
            };
            self.facing(c, |c| draw::lane(c, home, (angles[0].max(NEAR), angles[1].min(FAR)), false, &beam, &paint));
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
            Event::ScratchStep { index, lane, .. } => {
                let (at, r) = (self.receptor(lane), self.knob_radius(lane));
                self.fx.stroke(at, r, away(lane), color(index));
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
        self.scratching(dt, session);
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
        self.meter.update(dt, session);
    }

    /// Emits arrows and haze from a scratch while the platter turns.
    fn scratching(&mut self, dt: f32, session: &Session) {
        self.spray -= dt;
        if self.spray > 0.0 || !session.spinning() {
            return;
        }
        self.spray = 0.035;
        let near = self.chart.notes.partition_point(|n| n.start <= session.time() + 0.2);
        let busy = (0..near)
            .rev()
            .take(64)
            .find(|&i| session.note(i).phase == Phase::Active && self.chart.notes[i].kind.scratches());
        if let Some(i) = busy {
            let lane = self.chart.notes[i].lane;
            let color = match self.chart.notes[i].phrase {
                _ if self.euphoria > 0.5 => palette::SPARK,
                Some(_) => rgb(0xb4baff),
                None => palette::vivid(lane),
            };
            self.fx.spray(self.receptor(lane), away(lane), color);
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
            self.glitter = 0.05;
            for lane in [Lane::Green, Lane::Blue].into_iter().filter(|&l| session.lane_audible(l)) {
                let color = if self.euphoria > 0.5 { palette::SPARK } else { palette::vivid(lane) };
                self.fx.glitter(self.receptor(lane), color);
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

    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, session: &Session, now: f64) {
        self.facing(c, |c| self.draw_record(c, fonts, session, now));
    }

    fn draw_record(&self, c: &mut Canvas, fonts: &mut Fonts, session: &Session, now: f64) {
        self.surface(c, now);
        self.fire(c);
        self.ticks(c, now);
        self.freestyles(c, session, now);
        self.free_mixes(c, session, now);
        LANES.iter().for_each(|&l| notes::pocket(c, l));
        // Lanes whose knob is not where the chart wants it.
        let free = self.chart.free_at(now).is_some();
        let away =
            LANES.map(|l| !free && track::radius(l, session.mix()) != track::radius(l, self.chart.fader_at(now)));
        let wrong = |l: Lane| session.mix_lost() && away[l.index()];
        LANES
            .iter()
            .for_each(|&l| notes::knob(c, l, self.slide[l.index()].value, self.press[l.index()].value, wrong(l)));
        LANES.iter().for_each(|&l| self.lane(c, l, session, now, !away[l.index()]));
        LANES.iter().for_each(|&l| {
            notes::led(c, l, self.slide[l.index()].value, self.press[l.index()].value.clamp(0.0, 1.0), wrong(l))
        });
        self.fx.draw_under(c);
        let zones = self.zones(session, now);
        self.notes(c, fonts, session, now);
        zones.iter().for_each(|z| zones::arc(c, z));
        self.meter.draw(c, fonts, session);
        self.fx.draw(c, fonts);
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
            joints.insert(
                i,
                Joint { at, from: place(f.from), to: place(f.to), lit: (lit, lit), spike: true, depth: DEPTH },
            );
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
        let home = track::radius(lane, FaderPos::Center);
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
        let hidden: Vec<(f32, f32)> =
            if lane == Lane::Red { self.free(now).map(|f| f.1).collect() } else { self.free_faders(now).collect() };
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

    fn notes(&self, c: &mut Canvas, fonts: &mut Fonts, session: &Session, now: f64) {
        let all = &self.chart.notes;
        let from = all.partition_point(|n| n.start < now - self.longest - 1.0);
        let to = all.partition_point(|n| n.start < now + self.ahead());
        for (index, n) in all[from..to].iter().enumerate().map(|(i, n)| (i + from, n)).rev() {
            let state = session.note(index);
            if n.kind.is_free() || state.phase == Phase::Hit || self.angle(n.end, now) < NEAR - 0.03 {
                continue;
            }
            let look = NoteLook { white: n.phrase.is_some_and(|p| session.phrase_alive(p)), phase: state.phase };
            let Some(trial) = self.trial.filter(|t| n.start >= t.from - 1e-6) else {
                self.note(c, fonts, n, &look, now);
                continue;
            };
            let (size, strength) = trial.look(n.start - now);
            if strength > 0.0 {
                let r = track::radius(n.lane, self.chart.fader_at(n.start));
                let at = camera::screen(r, self.angle(n.start, now).max(PLAY_ANGLE), 0.0);
                c.scope(|c| {
                    c.scale_at(at, size, size).fade(strength);
                    self.note(c, fonts, n, &look, now);
                });
            }
        }
    }

    /// The freestyles in sight. They lie under the knobs and go on behind them.
    fn free(&self, now: f64) -> impl Iterator<Item = (&CompiledNote, (f32, f32))> {
        let seen = self.chart.notes.iter().take_while(move |n| n.start < now + self.ahead());
        let free =
            seen.filter(|n| n.kind.is_free()).map(move |n| (n, (self.angle(n.start, now), self.angle(n.end, now))));
        free.filter(|(_, (_, end))| *end > NEAR - 0.03)
    }

    fn freestyles(&self, c: &mut Canvas, session: &Session, now: f64) {
        for (n, angles) in self.free(now) {
            // Lights up with every tap.
            let playing = angles.0 <= PLAY_ANGLE && angles.1 > PLAY_ANGLE && session.time() > n.start - 0.2;
            let lit = if playing { (-5.0 * self.tone[n.lane.index()].pulse).exp() } else { 0.0 };
            let skin = Skin::new(n.lane, false, false).bleach(self.euphoria);
            let shown = self.trial.filter(|t| n.start >= t.from - 1e-6).map_or(1.0, |t| t.look(n.start - now).1);
            c.scope(|c| {
                c.fade(shown);
                notes::freestyle(c, track::radius(n.lane, FaderPos::Center), angles, skin, lit);
            });
        }
    }

    /// The zones in sight where the crossfader is free.
    fn free_faders(&self, now: f64) -> impl Iterator<Item = (f32, f32)> {
        let seen = self.chart.free_fader.iter().take_while(move |z| z.0 < now + self.ahead());
        seen.map(move |z| (self.angle(z.0, now), self.angle(z.1, now))).filter(|z| z.1 > NEAR - 0.03)
    }

    fn free_mixes(&self, c: &mut Canvas, session: &Session, now: f64) {
        for (i, angles) in self.free_faders(now).enumerate() {
            let playing = angles.0 <= PLAY_ANGLE && angles.1 > PLAY_ANGLE && session.free_fader().is_some();
            let shown = self.trial.map_or(1.0, |t| t.look(((angles.0 - PLAY_ANGLE) / TURN_RATE / self.speed) as f64).1);
            c.scope(|c| {
                c.fade(shown);
                for lane in [Lane::Green, Lane::Blue] {
                    let skin = Skin::new(lane, false, false).bleach(self.euphoria);
                    let on = playing && session.lane_audible(lane);
                    let lit = if on { 0.25 + 0.75 * (-5.0 * self.tone[lane.index()].pulse).exp() } else { 0.0 };
                    notes::mixing(c, lane, angles, skin, lit);
                    let hints = self.track.hints.iter().filter(|h| h.lane == lane && h.from < now + self.ahead());
                    for h in hints {
                        let at = (self.angle(h.from, now).max(angles.0), self.angle(h.to, now).min(angles.1));
                        // Behind the knobs is what the player made of it.
                        notes::stripe(c, lane, (at.0.max(PLAY_ANGLE), at.1), skin);
                    }
                }
                if i == 0 {
                    self.draw_trail(c, angles, now);
                }
            });
        }
    }

    /// The way the crossfader took, behind the knobs.
    fn draw_trail(&self, c: &mut Canvas, zone: (f32, f32), now: f64) {
        for (k, lane) in [Lane::Green, Lane::Blue].into_iter().enumerate() {
            let look = palette::beam(lane).mix(palette::EUPHORIA, self.euphoria);
            let places = self.trail.iter().map(|t| (self.angle(t.0, now), t.1[k]));
            let places: Vec<Vec2> = places
                .filter(|p| p.0 > (NEAR - 0.02).max(zone.0) && p.0 < PLAY_ANGLE.min(zone.1))
                .map(|p| camera::screen(p.1, p.0, 0.002))
                .collect();
            for w in places.windows(2) {
                c.line(w[0], w[1], 13.0, Paint::from(look.band.fade(0.75)).glow(8.0, look.light));
            }
            for w in places.windows(2) {
                c.line(w[0], w[1], 5.0, Paint::from(look.core));
            }
        }
    }

    fn note(&self, c: &mut Canvas, fonts: &mut Fonts, n: &CompiledNote, look: &NoteLook, now: f64) {
        let active = look.phase == Phase::Active;
        let missed = look.phase == Phase::Missed;
        let skin = Skin::new(n.lane, look.white, missed).bleach(if missed { 0.0 } else { self.euphoria });
        let (mut a, b) = (self.angle(n.start, now), self.angle(n.end, now));
        let r = track::radius(n.lane, self.chart.fader_at(n.start));
        c.scope(|c| {
            c.fade(if missed { 0.55 } else { 1.0 });
            if let NoteKind::Scratch { dir, .. } = n.kind {
                let steps: Vec<f32> = n.steps[..n.steps.len() - 1].iter().map(|&t| self.angle(t, now)).collect();
                return notes::scratch(c, fonts, r, &steps, dir, skin, active);
            }
            if let NoteKind::SlowScratch { dir, .. } = n.kind {
                return notes::slow_scratch(c, r, (a, b), dir, skin, active);
            }
            // While played, the head waits on the receptor.
            if active {
                a = PLAY_ANGLE;
            }
            match n.kind {
                NoteKind::Freestyle { .. } => notes::freestyle(c, r, (a, b), skin, 0.0),
                NoteKind::Hold { .. } => notes::hold(c, r, (a, b), skin, active),
                NoteKind::FreeScratch { .. } => {
                    let mut dice = Dice::new((self.clock * 40.0) as u32 + 1);
                    let shake = std::array::from_fn(|_| vec2(dice.range(-16.0, 16.0), dice.range(-16.0, 16.0)));
                    notes::free_scratch(c, fonts, r, (a, b), skin, active, shake);
                }
                _ => notes::gem(c, r, a, skin),
            }
        });
    }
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

/// Half the length of a step or spike along the lane.
const DEPTH: f32 = 38.0;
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
            // For a moment only: a short piece, or the foot of a spike.
            (false, false) if self.spike && moves => (self.at, self.at),
            (false, false) if self.spike => (self.at - self.depth + ROUND, self.at + self.depth - ROUND),
            (false, false) => return None,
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
            spikes: (0..4).map(|i| f(3 * PPQ + i * PPQ / 8, FaderPos::Right)).collect(),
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
