//! The sound of a record under a hand. Runs on the audio thread: no allocating in here.

use crate::filter::Svf;
use crate::mixer::Ramp;
use crate::plan::CHUNK;
use crate::sinc::{HALF, Sinc};
use std::f32::consts::TAU;

/// Speeds outside of this are no longer music.
const FASTEST: f32 = 4.0;
/// How quickly the record follows the hand, per second. The hand arrives in coarse steps, so small changes are
/// smoothed more than strokes.
const GRIP: (f32, f32) = (110.0, 260.0);
/// Travel of a stroke in seconds of music, until one was made.
const STROKE: f64 = 0.12;
/// Speeds above this are brought closer to it. A fast hand would otherwise be shrill.
const EASY: (f32, f32) = (0.7, 0.35);
/// Seconds over which a scratch fades when the record is let go, and until the record is back at its speed.
const LET_GO: f32 = 0.12;
const SPIN_UP: f32 = 0.40;
/// Seconds over which the loudness of the song is measured.
const LONG: f32 = 0.8;
/// Loudness of a scratch next to its lane.
const LEVEL: f32 = 0.55;
/// Seconds in which a stroke fades in, and how far behind the start of the drum hit it begins. The crack of a drum many
/// times a second is harsh.
const SOFT: f32 = 0.022;
const SKIP: f64 = 0.008;
/// Highest that is heard of a scratch in Hz: at rest, and more for each unit of speed.
const TOP: (f32, f32) = (900.0, 3_200.0);
/// How much of the song on the lane stays under the hand, and the highest that is left of it in Hz while the hand moves.
const STAY: f32 = 0.7;
const MUFFLED: f32 = 600.0;
const OPEN: f32 = 18_000.0;
/// The lowest that is heard of a scratch, in Hz.
const BASS: f32 = 170.0;
/// Mean square of a song at full volume without its bass, and how strongly scratches get quieter below that.
const FULL: f32 = 0.02;
const HUSH: f32 = 0.4;
/// How much quieter many strokes in a row get, how much each one adds to that, and the seconds it takes to pass.
const TIRED: f32 = 0.28;
const TIRING: f32 = 0.2;
const RECOVERY: f32 = 1.2;

/// Score of a clear hit. The best ones of a few seconds of music are at about 1, and rarely below 0.3.
const CLEAR: f32 = 0.25;

const SLOTS: usize = 128;

/// The music around the needle, in frames of the output.
pub(crate) struct Groove {
    frames: Vec<[[f32; 2]; CHUNK]>,
    /// Number of the chunk in each slot.
    holds: [i64; SLOTS],
}

impl Groove {
    pub fn new() -> Self {
        Self { frames: vec![[[0.0; 2]; CHUNK]; SLOTS], holds: [i64::MIN; SLOTS] }
    }

    /// For another song, or another version of it.
    pub fn forget(&mut self) {
        self.holds = [i64::MIN; SLOTS];
    }

    /// Makes sure that these frames are there. `cut` renders a chunk by its number.
    pub fn hold(&mut self, from: f64, to: f64, mut cut: impl FnMut(i64, &mut [[f32; 2]; CHUNK])) {
        let first = (from as i64 - HALF as i64).div_euclid(CHUNK as i64);
        let last = (to as i64 + HALF as i64 + 1).div_euclid(CHUNK as i64);
        for k in first..=last.min(first + SLOTS as i64 - 1) {
            let slot = k.rem_euclid(SLOTS as i64) as usize;
            if self.holds[slot] != k {
                self.holds[slot] = k;
                cut(k, &mut self.frames[slot]);
            }
        }
    }

    #[inline]
    fn frame(&self, i: i64) -> [f32; 2] {
        let k = i.div_euclid(CHUNK as i64);
        let slot = k.rem_euclid(SLOTS as i64) as usize;
        if self.holds[slot] == k { self.frames[slot][i.rem_euclid(CHUNK as i64) as usize] } else { [0.0; 2] }
    }
}

/// A drum hit in the song.
#[derive(Clone, Copy)]
struct Hit {
    /// Song time.
    at: f64,
    score: f32,
    /// Energy of its body: all of it, and in each range. And over how many frames.
    all: f32,
    body: [f32; 4],
    frames: u32,
}

/// Finds something worth scratching while the song plays: a clap or a snare, where every range gets louder at once. A
/// held note only slides up and down under a hand, like a finger on rubber.
pub(crate) struct Ear {
    split: [f32; 4],
    /// The same for what is really heard.
    mix: [f32; 4],
    /// Sums over the current step for each range, and how far it is.
    sums: [f32; 4],
    count: u32,
    /// Loudness of the last two steps. `None` after a jump.
    past: [Option<[f32; 4]>; 2],
    /// The best one, and one that is still sounding. Scores fade, so that newer ones win.
    best: Option<Hit>,
    next: Option<Hit>,
    /// Mean square of the song in each range.
    loud: [f32; 4],
    /// Frames heard so far.
    heard: f32,
}

impl Ear {
    /// Where the ranges are split, in Hz. The lowest one is not used.
    const SPLIT: [f32; 4] = [150.0, 600.0, 1_500.0, 4_000.0];
    /// Seconds of a step, of the part of a hit that is scratched, and until a hit counts for less.
    const STEP: f32 = 0.005;
    const BODY: f32 = 0.10;
    const FRESH: f32 = 4.0;
    /// Loudness grows with this power of the energy.
    const SENSE: f32 = 0.3;

    pub const fn new() -> Self {
        Self {
            split: [0.0; 4],
            mix: [0.0; 4],
            sums: [0.0; 4],
            count: 0,
            past: [None; 2],
            best: None,
            next: None,
            loud: [0.0; 4],
            heard: 0.0,
        }
    }

    /// The song continues somewhere else, which sounds like a hit.
    pub fn jump(&mut self) {
        (self.past, self.count, self.sums, self.next) = ([None; 2], 0, [0.0; 4], None);
    }

    /// Mean squares of a frame in each range, and of all of it. `low` are the filters.
    #[inline]
    fn ranges(low: &mut [f32; 4], s: [f32; 2], rate: f32) -> ([f32; 4], f32) {
        let x = (s[0] + s[1]) * 0.5;
        for (low, hz) in low.iter_mut().zip(Self::SPLIT) {
            *low += (x - *low) * (TAU * hz / rate).min(1.0);
        }
        let [a, b, c, d] = *low;
        ([b - a, c - b, d - c, x - d].map(|v| v * v), x * x)
    }

    /// The next frame of what the player hears, after effects. A scratch has to fit that.
    #[inline]
    pub fn weigh(&mut self, s: [f32; 2], rate: f32) {
        let (parts, _) = Self::ranges(&mut self.mix, s, rate);
        let share = self.share(rate);
        self.heard += 1.0;
        self.loud.iter_mut().zip(parts).for_each(|(loud, v)| *loud += (v - *loud) * share);
    }

    /// The next frame of the song, at song time `at`.
    #[inline]
    pub fn hear(&mut self, s: [f32; 2], at: f64, rate: f32) {
        let (parts, whole) = Self::ranges(&mut self.split, s, rate);
        self.sums.iter_mut().zip(parts).for_each(|(sum, v)| *sum += v);
        if let Some(h) = &mut self.next {
            h.all += whole;
            h.body.iter_mut().zip(parts).for_each(|(sum, v)| *sum += v);
            h.frames += 1;
            if h.frames as f32 >= Self::BODY * rate {
                // A kick drum is all bass.
                h.score *= h.body[1..].iter().sum::<f32>() / h.all.max(1e-9);
                if self.best.is_none_or(|b| h.score > b.score) {
                    self.best = Some(*h);
                }
                self.next = None;
            }
        }
        self.count += 1;
        if (self.count as f32) < Self::STEP * rate {
            return;
        }
        let now = self.sums.map(|v| (1.0 + 200.0 * (v / self.count as f32).sqrt()).ln());
        (self.sums, self.count) = ([0.0; 4], 0);
        if let Some(h) = &mut self.best {
            h.score *= (-Self::STEP / Self::FRESH).exp();
        }
        if let [Some(a), Some(b)] = self.past {
            let mut rise: [f32; 4] = std::array::from_fn(|i| (now[i] - a[i].min(b[i])).max(0.0));
            rise.sort_by(f32::total_cmp);
            // One range may be missing.
            let score = rise[1] * rise.iter().sum::<f32>();
            if score > self.next.map_or(0.05, |h| h.score) {
                self.next = Some(Hit { at: at - 2.0 * Self::STEP as f64, score, all: 0.0, body: [0.0; 4], frames: 0 });
            }
        }
        self.past = [self.past[1], Some(now)];
    }

    /// Whether it knows a hit that is good enough.
    pub fn sure(&self) -> bool {
        self.best().is_some_and(|h| h.score > CLEAR)
    }

    /// How much a new frame counts in the averages: more at first, so that they are right from the start.
    #[inline]
    pub fn share(&self, rate: f32) -> f32 {
        1.0 / (self.heard + 1.0).min(LONG * rate)
    }

    /// How loud something seems, from its mean squares in each range. Ears add up the ranges, so a clap that fills all
    /// of them seems louder than a soft chord with the same energy.
    fn seems(parts: [f32; 4]) -> f32 {
        parts.iter().map(|p| p.powf(Self::SENSE)).sum()
    }

    /// The best hit. One that has just begun is better than none.
    fn best(&self) -> Option<Hit> {
        self.best.or(self.next)
    }
}

/// Weights for reading music at different speeds, without aliasing.
pub(crate) struct Needle([(f32, Sinc); 5]);

impl Needle {
    pub fn new() -> Self {
        Self([1.0, 1.4, 2.0, 2.8, FASTEST].map(|v| (v, Sinc::new(v as f64))))
    }

    /// Music under the needle at a frame.
    pub fn read(&self, groove: &Groove, at: f64, speed: f32) -> [f32; 2] {
        let v = speed.clamp(1.0, FASTEST);
        let next = self.0.partition_point(|n| n.0 < v).max(1);
        let ((low, a), (high, b)) = (&self.0[next - 1], &self.0[next]);
        let k = (v - low) / (high - low);
        let base = at.floor();
        let (a, b) = (a.row(at - base), b.row(at - base));
        let first = base as i64 - HALF as i64 + 1;
        let mut out = [0.0; 2];
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            let f = groove.frame(first + i as i64);
            let h = a + (b - a) * k;
            out = [out[0] + f[0] * h, out[1] + f[1] * h];
        }
        out
    }
}

/// A record that was let go. It starts ahead of the song and gets up to speed until both are at the same place, so the
/// song goes on without a seam.
#[derive(Clone, Copy)]
struct SpinUp {
    /// Speed at the start, and the part of the way that is done.
    from: f32,
    done: f32,
}

impl SpinUp {
    fn speed(&self) -> f32 {
        1.0 - (1.0 - self.from) * (1.0 - self.done).powi(2)
    }
    /// Seconds ahead of the song: what the slower record falls behind until the end.
    fn ahead(&self) -> f64 {
        ((1.0 - self.from) * SPIN_UP / 3.0 * (1.0 - self.done).powi(3)) as f64
    }
}

/// One lane that can be scratched.
pub(crate) struct Scratch {
    pub active: bool,
    /// Song time under the needle.
    pos: f64,
    /// 1 while the scratch is heard instead of the song.
    mix: Ramp,
    /// Speed the hand asks for, 1 is normal.
    target: f32,
    /// The two stages that follow it.
    hand: [f32; 2],
    /// The hand has just come down.
    fresh: bool,
    /// Direction of the stroke, 0 at rest.
    way: f32,
    /// Song time where strokes start, and how far the last one went.
    cue: f64,
    travel: f64,
    /// The place the needle was lifted from, while it fades out.
    lifted: (f64, f32),
    spin: Option<SpinUp>,
    tired: f32,
    bass: Svf,
    treble: Svf,
    /// 0 at rest and near 1 while the hand moves, without edges.
    moves: f32,
    muffle: Svf,
    /// How much of the song stays, see [`STAY`].
    pub stay: f32,
    dull: Svf,
    /// Mean squares without the bass: of the song on this lane, whose bass is `low`, and of the hit at the cue in
    /// each range.
    song: f32,
    low: f32,
    under: Option<[f32; 4]>,
    /// Loudness of the scratch, from the song as it was before the hand came down.
    gain: f32,
}

impl Scratch {
    pub const fn new() -> Self {
        Self {
            active: false,
            pos: 0.0,
            mix: Ramp::new(0.0),
            target: 1.0,
            hand: [1.0; 2],
            fresh: false,
            way: 0.0,
            cue: 0.0,
            travel: STROKE,
            lifted: (0.0, 0.0),
            spin: None,
            tired: 0.0,
            bass: Svf::new(),
            treble: Svf::new(),
            moves: 0.0,
            muffle: Svf::new(),
            stay: STAY,
            dull: Svf::new(),
            song: 0.0,
            low: 0.0,
            under: None,
            gain: 0.0,
        }
    }

    /// `at` is the song time where the hand comes down.
    pub fn turn(&mut self, speed: f32, at: f64) {
        if !self.active && self.mix.now == 0.0 {
            *self = Self {
                pos: at,
                fresh: true,
                spin: self.spin,
                stay: self.stay,
                dull: self.dull,
                tired: self.tired,
                song: self.song,
                low: self.low,
                ..Self::new()
            };
        }
        self.active = true;
        let v = speed.abs();
        let eased = if v > EASY.0 { EASY.0 + (v - EASY.0) * EASY.1 } else { v };
        self.target = eased.min(FASTEST).copysign(speed);
    }

    /// The motor takes over.
    pub fn release(&mut self) {
        if self.active {
            self.active = false;
            self.spin = Some(SpinUp { from: self.hand[1].clamp(0.2, 0.6), done: 0.0 });
            self.dull = Svf::new();
        }
    }

    /// Stops at once, for a jump of the song.
    pub fn cut(&mut self) {
        (self.active, self.spin) = (false, None);
        self.mix = Ramp::new(0.0);
    }

    /// Whether the hand, or what it leaves behind, is heard in the next frames.
    pub fn heard(&self) -> bool {
        self.active || self.mix.now > 0.0
    }

    /// Whether the record is getting up to speed.
    pub fn spins(&self) -> bool {
        self.spin.is_some()
    }

    /// Like [`Self::prepare`], for a record that gets up to speed. `now` is the time of the song.
    pub fn prepare_spin(&self, groove: &mut Groove, now: f64, rate: f64, cut: impl FnMut(i64, &mut [[f32; 2]; CHUNK])) {
        if let Some(s) = self.spin {
            let at = (now + s.ahead()) * rate;
            groove.hold(at - CHUNK as f64, at + 2.0 * CHUNK as f64, cut);
        }
    }

    /// The next frame of the song on this lane, or of the record that gets up to its speed.
    #[inline]
    pub fn follow(&mut self, song: [f32; 2], now: f64, groove: &Groove, needle: &Needle, rate: f32) -> [f32; 2] {
        let Some(spin) = &mut self.spin else { return song };
        let v = spin.speed();
        let s = needle.read(groove, (now + spin.ahead()) * rate as f64, v.abs());
        // The song was heard until now, so it gives way without a click.
        let come = (spin.done * SPIN_UP / 0.03).min(1.0);
        spin.done += 1.0 / (SPIN_UP * rate);
        // Both are at the same place by now.
        let k = ((spin.done - 0.94) / 0.06).clamp(0.0, 1.0).max(1.0 - come);
        if spin.done >= 1.0 {
            self.spin = None;
        }
        let s = self.dull.low(s, 700.0 + 19_000.0 * v.abs().powf(1.5), rate);
        let level = v * v / (v * v + 0.02) * 1.02;
        std::array::from_fn(|c| s[c] * level + (song[c] - s[c] * level) * k)
    }

    /// Call before each chunk, also without a hand on the record.
    pub fn rest(&mut self, seconds: f32) {
        self.tired *= (-seconds / RECOVERY).exp();
    }

    /// Whether the hand came down since the last chunk.
    pub fn starts(&self) -> bool {
        self.fresh
    }

    /// Call before each chunk that is heard. `cut` renders the music, by the number of the chunk.
    pub fn prepare(
        &mut self,
        groove: &mut Groove,
        ear: &Ear,
        rate: f64,
        count: usize,
        mut cut: impl FnMut(i64, &mut [[f32; 2]; CHUNK]),
    ) {
        if self.fresh {
            self.fresh = false;
            let hit = ear.best();
            self.cue = hit.map_or(self.pos, |h| h.at + SKIP);
            self.under = hit.filter(|h| h.frames > 0).map(|h| h.body.map(|v| v / h.frames as f32));
            self.pos = self.cue;
            self.gain = self.fit(ear);
            self.way = 1.0;
            if self.target < 0.0 {
                self.pos += self.travel;
                (self.way, self.hand) = (-1.0, [0.0; 2]);
            }
            self.tired = (self.tired + TIRING).min(1.0);
        }
        if ear.heard < 0.2 * rate as f32 {
            // Too little of the song was heard to know how loud it is.
            self.gain = self.fit(ear);
        }
        self.stroke();
        let reach = self.hand[0].abs().max(self.hand[1].abs()).max(self.target.abs()) as f64 * count as f64 + 1.0;
        for at in [self.lifted.0 * rate, self.pos * rate].into_iter().skip((self.lifted.1 <= 0.0) as usize) {
            groove.hold(at - reach, at + reach, &mut cut);
        }
    }

    /// As loud as the song seems, and less on a lane that is only a small part of it.
    fn fit(&self, ear: &Ear) -> f32 {
        let all = ear.loud.iter().sum::<f32>().max(1e-9);
        let song = Ear::seems(ear.loud);
        let hit = self.under.map_or(song, Ear::seems).max(1e-6);
        let share = (self.song / all).clamp(0.18, 0.7);
        // In a quiet part there is nothing to cover a scratch.
        let quiet = (all / FULL).min(1.0).powf(HUSH).max(0.5);
        (song / hit).powf(0.5 / Ear::SENSE).min(3.0) * share.sqrt() * quiet * LEVEL
    }

    /// Every push starts at the cue, the way a DJ brings the record back to it.
    fn stroke(&mut self) {
        let v = self.hand[1];
        if v.abs() < 0.15 && self.target.abs() < 0.25 {
            self.way = 0.0;
        }
        let way = if v.abs() < 0.05 || v * self.target <= 0.0 { self.way } else { v.signum() };
        if way == self.way {
            return;
        }
        if way > 0.0 {
            self.lift(self.cue);
        } else {
            if self.way > 0.0 {
                self.travel = (self.pos - self.cue).clamp(0.05, 0.4);
            } else {
                self.lift(self.cue + self.travel);
            }
        }
        self.way = way;
        self.tired = (self.tired + TIRING).min(1.0);
    }

    fn lift(&mut self, to: f64) {
        self.lifted = (self.pos, 1.0);
        self.pos = to;
    }

    /// Measures the song on this lane. Call for every frame.
    #[inline]
    pub fn listen(&mut self, song: [f32; 2], share: f32, rate: f32) {
        let x = (song[0] + song[1]) * 0.5;
        self.low += (x - self.low) * TAU * BASS / rate;
        self.song += ((x - self.low).powi(2) - self.song) * share;
    }

    /// The next frame: the song with the hand on it. `ramp` is the step for a fade of 4 ms.
    pub fn next(&mut self, song: [f32; 2], groove: &Groove, needle: &Needle, rate: f32, ramp: f32) -> [f32; 2] {
        self.mix.target = self.active as u8 as f32;
        let mix = self.mix.tick(if self.active { ramp } else { 1.0 / (LET_GO * rate) });
        if let Some(s) = self.spin.filter(|_| !self.active) {
            self.target = s.speed();
        }
        let gap = (self.target - self.hand[1]).abs().min(1.0);
        let k = (GRIP.0 + (GRIP.1 - GRIP.0) * gap) / rate;
        self.hand[0] += (self.target - self.hand[0]) * k;
        self.hand[1] += (self.hand[0] - self.hand[1]) * k;
        let speed = self.hand[1];
        let v = speed.abs();
        let hz = rate as f64;

        let mut s = needle.read(groove, self.pos * hz, v);
        if self.lifted.1 > 0.0 {
            let old = needle.read(groove, self.lifted.0 * hz, v);
            let k = self.lifted.1;
            s = std::array::from_fn(|c| s[c] + (old[c] - s[c]) * k);
            self.lifted.0 += speed as f64 / hz;
            self.lifted.1 -= 1.0 / (SOFT * rate);
        }
        self.pos += speed as f64 / hz;

        // No rumble, and dull when slow.
        let s = self.bass.high(s, BASS, rate);
        let s = self.treble.low(s, TOP.0 + TOP.1 * v, rate);
        self.moves += (v * v / (v * v + 0.08) - self.moves) * 2.0 / (SOFT * rate);
        let level = self.gain * (1.0 - TIRED * self.tired) * self.moves * mix;
        // The song goes on below, duller with every stroke. That makes room for the scratch, so it can be soft.
        let song = self.muffle.low(song, OPEN * (MUFFLED / OPEN).powf(self.moves * mix), rate);
        let stay = 1.0 - (1.0 - self.stay) * mix;
        std::array::from_fn(|c| song[c] * stay + s[c] * level)
    }
}
