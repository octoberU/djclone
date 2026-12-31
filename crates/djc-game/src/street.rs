//! The cameras in the street: one behind the menus, which moves between the spots of the screens, and one for the
//! night behind a song.

use djc_core::{PPQ, TempoMap};
use djc_ui::anim::{Ease, Spring};
use djc_ui::{Color, Deck, RECORD, Stage, Vec2, Vec3, rgb, vec2, vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Title,
    Menu,
    Songs,
    Edit,
    Settings,
    Scores,
    Credits,
    /// After a song.
    Results,
    /// Right above the turntable.
    Deck,
}

struct Shot {
    eye: Vec3,
    look: Vec3,
    roll: f32,
    light: f32,
    soft: f32,
    tint: Color,
}

impl Spot {
    fn shot(self) -> Shot {
        let shot = |eye, look, roll, light, soft, tint| Shot { eye, look, roll, light, soft, tint: rgb(tint) };
        match self {
            Spot::Title => shot(vec3(0.1, 0.85, 8.7), vec3(-0.05, 2.62, 0.0), 0.0, 0.95, 0.10, 0xc026a8),
            Spot::Menu => shot(vec3(1.3, 1.55, 6.7), vec3(0.35, 2.35, 0.0), 0.030, 0.80, 0.18, 0xc026a8),
            Spot::Songs => shot(vec3(3.9, 1.75, 5.4), vec3(2.0, 1.75, 0.0), -0.030, 0.62, 0.30, 0xd8401c),
            Spot::Edit => shot(vec3(-0.7, 0.85, 4.3), vec3(-1.7, 1.45, 0.0), 0.035, 0.70, 0.22, 0xe0a020),
            Spot::Settings => shot(vec3(-2.7, 1.5, 5.6), vec3(-4.6, 2.15, 0.0), -0.030, 0.62, 0.32, 0x2a9d9d),
            Spot::Scores => shot(vec3(4.2, 1.8, 6.4), vec3(5.4, 3.1, 0.0), 0.030, 0.62, 0.30, 0xe0a020),
            Spot::Credits => shot(vec3(-5.2, 1.6, 6.6), vec3(-5.6, 3.2, 0.0), -0.025, 0.62, 0.30, 0xc026a8),
            Spot::Results => shot(vec3(0.9, 1.15, 7.3), vec3(1.9, 2.65, 0.0), -0.022, 0.72, 0.24, 0xc026a8),
            Spot::Deck => shot(vec3(1.45, 2.00, 3.15), vec3(2.22, 1.10, 1.62), 0.045, 0.95, 0.35, 0xc026a8),
        }
    }
}

/// Seconds the needle takes to come down, and the dive into the groove after it.
pub const DIVE: f32 = 0.9;

/// Eases in as well as out: a spring that follows another spring.
struct Glide {
    lead: Spring,
    body: Spring,
}

impl Glide {
    fn new(v: f32) -> Self {
        Self { lead: Spring::new(v, 1.9, 1.0), body: Spring::new(v, 0.92, 0.92) }
    }
    fn tick(&mut self, dt: f32) {
        self.body.target = self.lead.tick(dt);
        self.body.tick(dt);
    }
    fn arrive(&mut self) {
        self.lead.snap(self.lead.target);
        self.body.snap(self.lead.target);
    }
}

pub struct Street {
    eye: [Glide; 3],
    look: [Glide; 3],
    roll: Glide,
    light: Spring,
    soft: Spring,
    tint: Color,
    tint_to: Color,
    pub label: Color,
    arm: Spring,
    turn: f32,
    time: f32,
    /// Strength of the beat, set for one frame by whoever plays music.
    kick: Option<f32>,
    beat: f32,
    /// Where the player points, smoothed. The camera leans a little with it.
    pub gaze: Vec2,
    settled: bool,
    /// Skips the camera moves, for single pictures.
    pub still: bool,
}

impl Default for Street {
    fn default() -> Self {
        let s = Spot::Title.shot();
        // Starts further back and moves in.
        let eye = s.eye + vec3(0.6, 0.9, 1.6);
        Self {
            eye: eye.to_array().map(Glide::new),
            look: s.look.to_array().map(Glide::new),
            roll: Glide::new(0.0),
            light: Spring::new(0.0, 0.8, 1.0),
            soft: Spring::new(0.6, 0.76, 0.95),
            tint: s.tint,
            tint_to: s.tint,
            label: rgb(0xe0301e),
            arm: Spring::new(0.0, 0.75, 0.9),
            turn: 0.0,
            time: 0.0,
            kick: None,
            beat: 0.0,
            gaze: Vec2::ZERO,
            settled: false,
            still: false,
        }
    }
}

impl Street {
    pub fn new(still: bool) -> Self {
        Self { still, ..Self::default() }
    }

    pub fn tick(&mut self, dt: f32, pointer: Option<Vec2>) {
        self.time += dt;
        self.tint = self.tint.mix(self.tint_to, 1.0 - (-dt * 4.0).exp());
        self.turn = (self.turn + dt * 3.49) % std::f32::consts::TAU;
        for s in self.eye.iter_mut().chain(&mut self.look).chain([&mut self.roll]) {
            s.tick(dt);
        }
        for s in [&mut self.light, &mut self.soft, &mut self.arm] {
            s.tick(dt);
        }
        // Without music the lamps pulse slowly.
        let idle = 0.30 * (1.0 - (self.time * 1.55).fract()).powi(3);
        self.beat += (self.kick.take().unwrap_or(idle) - self.beat) * (1.0 - (-dt * 40.0).exp());
        let to = pointer.map_or(Vec2::ZERO, |p| {
            ((p - vec2(960.0, 600.0)) / vec2(960.0, 600.0)).clamp(Vec2::splat(-1.0), Vec2::ONE)
        });
        self.gaze += (to - self.gaze) * (1.0 - (-dt * 5.0).exp());
    }

    /// Pulses with the music. `beat` is the position in the song, in beats.
    pub fn hear(&mut self, beat: f64) {
        self.kick = Some((1.0 - beat.rem_euclid(1.0) as f32).powi(4));
    }

    /// Makes lamps and loudspeakers react to something other than music, from 0 to 1.
    pub fn jolt(&mut self, k: f32) {
        self.kick = Some(k);
    }

    /// Lowers the needle, or puts the arm back on its rest.
    pub fn needle(&mut self, down: bool) {
        self.arm.target = down as u32 as f32;
    }

    pub fn beat(&self) -> f32 {
        self.beat
    }

    /// The picture for a spot.
    pub fn at(&mut self, spot: Spot) -> Stage {
        let s = spot.shot();
        for (spring, v) in self.eye.iter_mut().zip(s.eye.to_array()).chain(self.look.iter_mut().zip(s.look.to_array()))
        {
            spring.lead.target = v;
        }
        (self.roll.lead.target, self.light.target, self.soft.target) = (s.roll, s.light, s.soft);
        if spot != Spot::Deck {
            self.arm.target = 0.0;
        }
        self.tint_to = s.tint;
        if self.still || !self.settled {
            self.tint = s.tint;
        }
        if self.still {
            self.eye.iter_mut().chain(&mut self.look).chain([&mut self.roll]).for_each(Glide::arrive);
            for s in [&mut self.light, &mut self.soft, &mut self.arm] {
                s.snap(s.target);
            }
        }
        self.settled = true;
        let v = |s: &[Glide; 3]| Vec3::from_array(s.each_ref().map(|s| s.body.value));
        // Handheld sway.
        let t = self.time;
        let sway = vec3((t * 0.41).sin() + 0.5 * (t * 0.97 + 1.0).sin(), 0.7 * (t * 0.53 + 2.0).sin(), 0.0) * 0.035;
        let lean = vec3(self.gaze.x * 0.22, -self.gaze.y * 0.10, 0.0);
        Stage {
            eye: v(&self.eye) + sway + lean,
            look: v(&self.look) + sway * 0.4,
            roll: self.roll.body.value + 0.004 * (t * 0.37).sin(),
            time: t,
            beat: self.beat,
            light: self.light.value.max(0.0),
            soft: self.soft.value.clamp(0.0, 1.0),
            tint: self.tint,
            deck: Deck { turn: self.turn, arm: self.arm.value, label: self.label },
            ..Default::default()
        }
    }

    /// The dive from above the turntable into the groove, from 0 to 1.
    pub fn dive(&mut self, k: f32) -> Stage {
        let mut s = self.at(Spot::Deck);
        s.deck.arm = 1.0;
        // Accelerates.
        let fall = k * k * (1.9 - 0.9 * k);
        let groove = RECORD + vec3(-0.02, 0.035, 0.36);
        let ahead = RECORD + vec3(0.62, -0.02, 0.10);
        s.eye = s.eye.lerp(groove, fall);
        s.look = s.look.lerp(ahead, (k * 1.2).min(1.0).powi(2));
        s.roll += 0.55 * fall;
        s.focal *= 1.0 - 0.38 * fall;
        s.soft = s.soft + (1.0 - s.soft) * fall;
        s.light *= 1.0 - ((k - 0.62) / 0.38).clamp(0.0, 1.0).powi(2);
        s
    }
}

/// The shortest time between two swipes of the camera behind a song.
const REST: f64 = 6.0;
/// How long a swipe takes.
const SWIPE: f64 = 0.62;

/// Where the camera stands between two swipes, how it drifts there each second, and the color of the light.
const VIEWS: [([f32; 3], [f32; 3], [f32; 3], f32, u32); 6] = [
    ([0.3, 1.0, 8.6], [0.0, 3.0, 0.0], [0.05, 0.02, -0.05], 0.00, 0x5a2ae0),
    ([-2.2, 0.7, 5.0], [-5.2, 2.6, 0.0], [-0.04, 0.02, 0.02], 0.05, 0xc026a8),
    ([4.2, 1.5, 5.8], [1.7, 2.7, 0.0], [0.05, 0.0, -0.03], -0.05, 0x1f6fe0),
    ([5.0, 0.7, 5.6], [7.4, 2.9, 0.0], [0.04, 0.03, 0.0], -0.04, 0xd02a50),
    ([-5.4, 2.0, 6.8], [-1.6, 3.2, 0.0], [0.05, -0.01, -0.03], 0.04, 0x18a090),
    ([1.0, 2.3, 7.2], [3.6, 2.3, 0.0], [-0.05, 0.0, 0.03], 0.05, 0x7a30e8),
];

/// Brightness of the street behind the highway.
pub const NIGHT: f32 = 0.62;

/// The street at night, behind a song. Everything is derived from the song time, so it stops in a pause and runs
/// backwards in a rewind.
pub struct Night {
    tempo: TempoMap,
    /// Times when the camera swipes, always on the first beat of a bar.
    swipes: Vec<f64>,
    /// The view to begin with, and since when it is there.
    first: (usize, f64),
}

impl Night {
    /// Goes on from the view of another song that ends at a time, with a swipe.
    pub fn after(mut self, old: &Self, end: f64) -> Self {
        let count = old.swipes.partition_point(|&s| s < end - 1e-3);
        let since = if count == 0 { old.first.1 } else { old.swipes[count - 1] };
        self.first = (old.first.0 + count, since - end);
        self.swipes.insert(0, 0.0);
        self
    }

    pub fn new(tempo: &TempoMap, end: f64) -> Self {
        let bar = |n: i32| tempo.seconds(n * 4 * PPQ);
        let (mut swipes, mut n) = (vec![], 0);
        while bar(n) < end {
            // The next power of two of bars that is at least `REST` away.
            let Some(next) = (0..8).map(|k| n + (1 << k)).find(|&m| bar(m) - bar(n) >= REST) else { break };
            n = next;
            swipes.push(bar(n));
        }
        Self { tempo: tempo.clone(), swipes, first: (0, 0.0) }
    }

    pub fn at(&self, time: f64, light: f32) -> Stage {
        let count = self.swipes.partition_point(|&s| s <= time);
        let since = |n: usize| (time - if n == 0 { self.first.1 } else { self.swipes[n - 1] }) as f32;
        let place = |n: usize| {
            let (eye, look, drift, roll, tint) = VIEWS[(self.first.0 + n) % VIEWS.len()];
            // The drift levels off, in case the song has no next swipe.
            let t = 12.0 * (since(n) / 12.0).tanh();
            (
                Vec3::from_array(eye) + Vec3::from_array(drift) * t,
                Vec3::from_array(look) + Vec3::from_array(drift) * t * 0.4,
                roll,
                rgb(tint),
            )
        };
        let (mut eye, mut look, mut roll, mut tint) = place(count);
        if count > 0 && (since(count) as f64) < SWIPE {
            // Starts on the beat and eases into the new place.
            let k = since(count) / SWIPE as f32;
            let k = Ease::OutCubic.at(k * k * (3.0 - 2.0 * k));
            let from = place(count - 1);
            // Rolls into the direction of travel.
            let lean = 0.10 * (k * std::f32::consts::PI).sin() * (look.x - from.1.x).signum();
            (eye, look, roll, tint) =
                (from.0.lerp(eye, k), from.1.lerp(look, k), from.2 + (roll - from.2) * k + lean, from.3.mix(tint, k));
        }
        let beat = self.tempo.beat(time);
        let kick = (1.0 - beat.rem_euclid(1.0) as f32).powi(3);
        // Zooms in and out once a bar: in over the first 0.3 of it, back over the rest.
        const CLOSER: f32 = 0.3;
        let bar = (beat / 4.0).rem_euclid(1.0) as f32;
        let bar = if bar < CLOSER { bar / CLOSER } else { 1.0 - (bar - CLOSER) / (1.0 - CLOSER) };
        let bar = bar * bar * (3.0 - 2.0 * bar);
        let t = time as f32;
        Stage {
            eye: eye + vec3((t * 0.41).sin(), 0.7 * (t * 0.53).sin(), 0.0) * 0.03,
            look,
            roll,
            focal: 1500.0 + 9.0 * bar,
            time: t + 100.0,
            beat: kick,
            light,
            night: 1.0,
            soft: 0.45,
            tint,
            deck: Deck { turn: (t * 3.49).rem_euclid(std::f32::consts::TAU), arm: 1.0, label: rgb(0xe0301e) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_arrives_and_never_goes_through_the_wall() {
        use Spot::*;
        let mut s = Street::default();
        for spot in [Menu, Songs, Deck, Results, Songs, Menu, Settings, Credits, Scores, Edit, Title] {
            s.at(spot);
            for _ in 0..400 {
                s.tick(0.01, None);
                let at = s.at(spot);
                assert!(at.eye.z > 1.5 && at.eye.y > 0.2 && at.eye.is_finite(), "{spot:?}: {}", at.eye);
            }
            assert!(s.at(spot).eye.distance(spot.shot().eye) < 0.12, "{spot:?}");
        }
        s.still = true;
        assert!((0..=20).all(|i| s.dive(i as f32 / 20.0).eye.y > RECORD.y), "above the record all the way down");
        assert_eq!(s.dive(1.0).light, 0.0);
    }

    #[test]
    fn swipes_land_on_bars_and_never_come_close() {
        for bpm in [62.0, 80.0, 100.0, 128.0, 174.0, 240.0] {
            let tempo = TempoMap::constant(bpm, 0.37);
            let night = Night::new(&tempo, 200.0);
            assert!(night.swipes.len() > 10, "{bpm}: {}", night.swipes.len());
            assert!(night.swipes.windows(2).all(|s| s[1] - s[0] >= REST - 1e-9), "{bpm}");
            for s in &night.swipes {
                let bar = tempo.beat(*s) / 4.0;
                assert!((bar - bar.round()).abs() < 1e-3, "{bpm}: bar {bar}");
            }
            // A swipe is fast, but over so short a time only a cut would move it this far.
            let (mut last, mut focal) = (night.at(-3.0, 1.0).eye, night.at(-3.0, 1.0).focal);
            for i in 0..60_000 {
                let s = night.at(-3.0 + i as f64 / 600.0, 1.0);
                assert!(s.eye.z > 1.5 && s.eye.y > 0.3 && s.eye.is_finite());
                assert!(s.eye.distance(last) < 0.08, "{bpm}: a jump of {} at {i}", s.eye.distance(last));
                // The zoom is never a jolt either, not even in a fast song.
                assert!((s.focal - focal).abs() < 0.1, "{bpm}: the zoom jumps from {focal} to {} at {i}", s.focal);
                (last, focal) = (s.eye, s.focal);
            }
        }
    }
}
