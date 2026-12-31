//! Runs on the audio thread: no allocating, freeing, locking or I/O in here.

use crate::Clip;
use crate::effect::{EffectSetup, Rack};
use crate::pad::Pad;
use crate::plan::{CHUNK, Lanes, Memory, Plan, SILENT};
use crate::scratch::{Ear, Groove, Needle, Scratch};
use djc_core::Cuts;
use std::sync::Arc;

pub const STEM_COUNT: usize = 4;
/// The lane of the samples.
const RED: usize = 1;
/// Stems 0 to 2 are the green, red and blue lanes. This one belongs to no lane and always plays.
pub const STEM_BACKING: usize = 3;
const MAX_VOICES: usize = 48;

/// The audio of a song. All stems share one timeline.
#[derive(Clone, Default)]
pub struct Music {
    pub stems: [Option<Arc<Clip>>; STEM_COUNT],
    pub gain: f32,
    /// A mix that is rendered while it plays, instead of finished stems.
    pub live: Option<Arc<Plan>>,
    /// Loop: jumps from the second time to the first. Seconds. If that is later, it skips what is in between once.
    pub around: Option<(f64, f64)>,
}

impl Music {
    pub fn seconds(&self) -> f64 {
        self.stems
            .iter()
            .flatten()
            .map(|c| c.seconds())
            .chain(self.live.iter().map(|p| p.seconds()))
            .fold(0.0, f64::max)
    }
}

pub enum Command {
    Play {
        id: u32,
        music: Arc<Music>,
        at: f64,
        fade: f32,
    },
    /// Starts when the music that plays now gets to a time, which then fades out under it. Replaces an earlier one.
    Next {
        id: u32,
        music: Arc<Music>,
        at: f64,
        fade: f32,
    },
    Stop {
        fade: f32,
    },
    /// Slows down to a stop, with the pitch.
    Brake {
        seconds: f32,
    },
    /// Continues with another version of the same music.
    Swap(Arc<Music>),
    Pause(bool),
    Seek(f64),
    /// Pulls the record back to a time, faster and faster, and goes on from there after `seconds`. With a `beat` in
    /// seconds it takes up to that much longer, so that the beat goes on as if nothing had happened.
    SpinBack {
        to: f64,
        seconds: f64,
        beat: f64,
    },
    StemGain {
        stem: usize,
        gain: f32,
    },
    /// Where the crossfader is at which song time, and which stems it cuts. With `None` only their gains count.
    Cuts(Option<([bool; STEM_COUNT], Cuts)>),
    /// Speed of the scratch on one lane, 1 is normal. `None` ends it.
    Scratch {
        stem: usize,
        speed: Option<f32>,
    },
    /// Between these song times the red lane is a sampler: silent until a tap plays it from the start.
    Freestyle(Option<(f64, f64)>),
    /// A tap in it when the song gets to a time, or now.
    Tap(Option<f64>),
    /// Changes the effect. The dial starts at 0.
    Effect(Option<EffectSetup>),
    /// Amount of the effect, -1 to 1.
    Dial(f32),
    Sfx {
        clip: Arc<Clip>,
        gain: f32,
        pan: f32,
        pitch: f32,
    },
    Volumes {
        master: f32,
        music: f32,
        sfx: f32,
    },
}

/// Sent back to the game thread to be freed there.
pub enum Trash {
    Music(#[allow(dead_code)] Arc<Music>),
    Clip(#[allow(dead_code)] Arc<Clip>),
}

/// Which song time a device frame plays, and how fast the song moves there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Anchor {
    pub frame: u64,
    pub song: f64,
    pub rate: f64,
    /// Which `Play` this belongs to.
    pub id: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct Ramp {
    pub now: f32,
    pub target: f32,
}

impl Ramp {
    pub const fn new(v: f32) -> Self {
        Self { now: v, target: v }
    }
    #[inline]
    pub fn tick(&mut self, step: f32) -> f32 {
        self.now += (self.target - self.now).clamp(-step, step);
        self.now
    }
}

struct Deck {
    id: u32,
    music: Arc<Music>,
    /// The version before the last swap, and its level while it fades out.
    old: Option<(Arc<Music>, f32)>,
    memory: [Memory; 2],
    /// The current chunk of a live mix.
    lanes: Lanes,
    /// Filters for the music being scratched, and the chunk they were used for last.
    hand: Memory,
    hand_at: i64,
    /// Song time. Negative during the lead-in.
    pos: f64,
    paused: bool,
    fade: Ramp,
    fade_step: f32,
    stopping: bool,
    spin: Option<Spin>,
    /// Quiet while a spinback stands still.
    spin_level: Ramp,
    /// Current speed while stopping, and how much it drops per frame.
    brake: Option<(f64, f64)>,
}

/// Music that waits for the end of the one before.
struct Next {
    id: u32,
    music: Arc<Music>,
    at: f64,
    fade: f32,
}

/// What is left of a song while the next one plays already. Nobody has a hand on it any more.
struct Tail {
    music: Arc<Music>,
    pos: f64,
    gains: [f32; STEM_COUNT],
    level: f32,
    step: f32,
}

/// A hand pulling the record back.
struct Spin {
    from: f64,
    to: f64,
    /// Length and time since the start, in seconds.
    seconds: f64,
    time: f64,
    /// Speed in the current chunk, 1 is normal.
    speed: f64,
}

impl Spin {
    /// Song time after a part of the way: slow at first, then fast, and caught at the end.
    fn place(&self, time: f64) -> f64 {
        let u = (time / self.seconds).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * (1.0 - (1.0 - u * u).powf(1.6))
    }
    fn over(&self) -> bool {
        self.time > self.seconds - 1e-9
    }
    /// Mean speed over the next `dt` seconds.
    fn speed(&self, dt: f64) -> f64 {
        (self.place(self.time + dt) - self.place(self.time)) / dt
    }
}

impl Deck {
    fn new(id: u32, music: Arc<Music>, pos: f64, fade: f32, rate: u32) -> Self {
        Self {
            id,
            music,
            old: None,
            memory: [Memory::new(); 2],
            lanes: SILENT,
            hand: Memory::new(),
            hand_at: i64::MIN,
            pos,
            paused: false,
            fade: Ramp { now: if fade > 0.0 { 0.0 } else { 1.0 }, target: 1.0 },
            fade_step: if fade > 0.0 { 1.0 / (fade * rate as f32) } else { 1.0 },
            stopping: false,
            spin: None,
            spin_level: Ramp::new(1.0),
            brake: None,
        }
    }

    /// Mean speed of the song over the next `dt` seconds.
    fn speed(&self, dt: f64) -> f64 {
        match (&self.spin, self.brake) {
            (Some(s), _) if !s.over() => s.speed(dt),
            (None, Some((speed, _))) => speed,
            _ => 1.0,
        }
    }

    /// Moves a spinback on by a chunk of `dt` seconds.
    fn pull(&mut self, dt: f64) {
        let Some(s) = &mut self.spin else { return };
        if s.over() {
            self.pos = s.to;
            self.spin = None;
            return;
        }
        s.time += dt;
        s.speed = (s.place(s.time) - self.pos) / dt;
    }

    /// The song at normal speed, for a hand to scratch: chunk number `k` since its start. `gains` is the level of each
    /// lane.
    fn cut(&mut self, gains: [f32; STEM_COUNT], k: i64, rate: u32, out: &mut [[f32; 2]; CHUNK]) {
        let time = |n: i64| (k * CHUNK as i64 + n) as f64 / rate as f64;
        let mut lanes = SILENT;
        if let Some(plan) = &self.music.live {
            let step = plan.rate as f64 / rate as f64;
            if self.hand_at != k - 1 {
                // Lets the filters settle.
                self.hand = Memory::new();
                let from = time(-(CHUNK as i64)) * plan.rate as f64;
                plan.render(&mut self.hand, from, step, CHUNK, &mut lanes);
                lanes = SILENT;
            }
            plan.render(&mut self.hand, time(0) * plan.rate as f64, step, CHUNK, &mut lanes);
            self.hand_at = k;
        } else {
            for (lane, clip) in lanes.iter_mut().zip(&self.music.stems) {
                let Some(clip) = clip else { continue };
                for (n, o) in lane.iter_mut().enumerate() {
                    *o = clip.sample(time(n as i64) * clip.rate as f64);
                }
            }
        }
        for (n, o) in out.iter_mut().enumerate() {
            *o = std::array::from_fn(|c| lanes.iter().zip(gains).map(|(l, g)| l[n][c] * g).sum());
        }
    }

    /// Renders the next chunk of a live mix. After a swap it crossfades from the old version for 5 ms, against
    /// clicks.
    fn fill(&mut self, rate: u32, count: usize) {
        let speed = self.spin.as_ref().map_or(1.0, |s| s.speed);
        let make = |music: &Music, memory: &mut Memory, lanes: &mut Lanes| {
            let Some(plan) = &music.live else { return };
            let step = plan.rate as f64 / rate as f64 * speed;
            let from = self.pos * plan.rate as f64;
            // At normal speed stay on whole frames, so nothing is interpolated.
            let from = if step == 1.0 { from.round() } else { from };
            plan.render(memory, from, step, count, lanes);
        };
        self.lanes = SILENT;
        make(&self.music, &mut self.memory[0], &mut self.lanes);
        let Some((old, left)) = &mut self.old else { return };
        if old.live.is_none() || self.music.live.is_none() {
            *left = 0.0;
            return;
        }
        let mut lanes = SILENT;
        make(old, &mut self.memory[1], &mut lanes);
        for n in 0..count {
            for (new, old) in self.lanes.iter_mut().zip(&lanes) {
                new[n] = std::array::from_fn(|c| new[n][c] + (old[n][c] - new[n][c]) * *left);
            }
            *left = (*left - 200.0 / rate as f32).max(0.0);
        }
    }
}

struct Voice {
    clip: Arc<Clip>,
    pos: f64,
    step: f64,
    gain: [f32; 2],
}

pub struct Mixer {
    rate: u32,
    deck: Option<Deck>,
    next: Option<Next>,
    tail: Option<Tail>,
    stem_gain: [Ramp; STEM_COUNT],
    /// The gains that were asked for, before `cuts`.
    asked: [f32; STEM_COUNT],
    cuts: Option<([bool; STEM_COUNT], Cuts)>,
    scratch: [Scratch; 3],
    grooves: [Groove; 3],
    /// The lanes alone, for records that were let go.
    spun: [Groove; 3],
    /// Level of every lane in each groove.
    under: [[f32; STEM_COUNT]; 3],
    ear: Ear,
    /// Hears everything but the red lane.
    ear_off_red: Ear,
    pad: Pad,
    needle: Needle,
    rack: Rack,
    voices: Vec<Voice>,
    master: Ramp,
    music: Ramp,
    sfx: Ramp,
    commands: rtrb::Consumer<Command>,
    trash: rtrb::Producer<Trash>,
}

impl Mixer {
    pub fn new(rate: u32, commands: rtrb::Consumer<Command>, trash: rtrb::Producer<Trash>) -> Self {
        Self {
            rate,
            deck: None,
            next: None,
            tail: None,
            stem_gain: [Ramp::new(1.0); STEM_COUNT],
            asked: [1.0; STEM_COUNT],
            cuts: None,
            scratch: std::array::from_fn(|_| Scratch::new()),
            grooves: std::array::from_fn(|_| Groove::new()),
            spun: std::array::from_fn(|_| Groove::new()),
            under: [[0.0; STEM_COUNT]; 3],
            ear: Ear::new(),
            ear_off_red: Ear::new(),
            pad: Pad::new(),
            needle: Needle::new(),
            rack: Rack::new(),
            voices: Vec::with_capacity(MAX_VOICES),
            master: Ramp::new(1.0),
            music: Ramp::new(1.0),
            sfx: Ramp::new(1.0),
            commands,
            trash,
        }
    }

    /// For a new device. Positions are in seconds, so playback just goes on.
    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.grooves.iter_mut().chain(&mut self.spun).for_each(Groove::forget);
    }

    fn discard(trash: &mut rtrb::Producer<Trash>, item: Trash) {
        if let Err(rtrb::PushError::Full(item)) = trash.push(item) {
            // The game stopped emptying the queue. Leak it, since freeing megabytes here could cause a dropout.
            std::mem::forget(item);
        }
    }

    fn discard_deck(trash: &mut rtrb::Producer<Trash>, deck: Deck) {
        Self::discard(trash, Trash::Music(deck.music));
        if let Some((old, _)) = deck.old {
            Self::discard(trash, Trash::Music(old));
        }
    }

    /// Everything around the deck as it is for a new song.
    fn clear(&mut self) {
        self.stem_gain = [Ramp::new(1.0); STEM_COUNT];
        (self.asked, self.cuts) = ([1.0; STEM_COUNT], None);
        self.rack.jump();
        self.scratch.iter_mut().for_each(Scratch::cut);
        (self.ear, self.ear_off_red) = (Ear::new(), Ear::new());
        self.pad.set(None, self.rate as f32);
        self.pad.cut();
        self.pad.forget();
        self.grooves.iter_mut().chain(&mut self.spun).for_each(Groove::forget);
    }

    fn drop_next(&mut self) {
        if let Some(next) = self.next.take() {
            Self::discard(&mut self.trash, Trash::Music(next.music));
        }
    }

    fn drop_tail(&mut self) {
        if let Some(tail) = self.tail.take() {
            Self::discard(&mut self.trash, Trash::Music(tail.music));
        }
    }

    /// Goes over to the next song if its time comes in this block. It then begins with the silence that is left until
    /// then, so that it is exactly in time.
    fn turn_over(&mut self, block: f64) {
        let due = |d: &Deck, n: &Next| {
            d.pos + block > n.at && !d.paused && !d.stopping && d.spin.is_none() && d.brake.is_none()
        };
        if !matches!((&self.deck, &self.next), (Some(d), Some(n)) if due(d, n)) {
            return;
        }
        let (Some(d), Some(n)) = (self.deck.take(), self.next.take()) else { return };
        self.drop_tail();
        self.tail = Some(Tail {
            music: d.music.clone(),
            pos: d.pos,
            gains: self.stem_gain.each_ref().map(|g| g.now),
            level: d.fade.now,
            step: 1.0 / (n.fade.max(0.01) * self.rate as f32),
        });
        self.deck = Some(Deck::new(n.id, n.music, d.pos - n.at, 0.0, self.rate));
        Self::discard_deck(&mut self.trash, d);
        self.clear();
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Play { id, music, at, fade } => {
                if let Some(old) = self.deck.replace(Deck::new(id, music, at, fade, self.rate)) {
                    Self::discard_deck(&mut self.trash, old);
                }
                self.drop_next();
                self.drop_tail();
                self.clear();
            }
            Command::Next { id, music, at, fade } => {
                self.drop_next();
                self.next = Some(Next { id, music, at, fade });
            }
            Command::Stop { fade } => {
                self.drop_next();
                if let Some(t) = &mut self.tail {
                    t.step = t.step.max(if fade > 0.0 { 1.0 / (fade * self.rate as f32) } else { 1.0 });
                }
                if let Some(d) = &mut self.deck {
                    d.stopping = true;
                    d.fade.target = 0.0;
                    d.fade_step = if fade > 0.0 { 1.0 / (fade * self.rate as f32) } else { 1.0 };
                }
            }
            Command::Brake { seconds } => {
                self.drop_next();
                self.drop_tail();
                if let Some(d) = &mut self.deck {
                    d.brake = Some((1.0, 1.0 / (seconds.max(0.05) as f64 * self.rate as f64)));
                    // The fade ends together with the movement.
                    d.stopping = true;
                    d.fade.target = 0.0;
                    d.fade_step = 1.0 / (seconds.max(0.05) * self.rate as f32);
                }
            }
            Command::Swap(music) => match &mut self.deck {
                Some(d) => {
                    let old = std::mem::replace(&mut d.music, music);
                    d.memory[1] = d.memory[0];
                    self.pad.forget();
                    self.grooves.iter_mut().chain(&mut self.spun).for_each(Groove::forget);
                    if let Some((older, _)) = d.old.replace((old, 1.0)) {
                        Self::discard(&mut self.trash, Trash::Music(older));
                    }
                }
                None => Self::discard(&mut self.trash, Trash::Music(music)),
            },
            Command::Pause(p) => {
                if let Some(d) = &mut self.deck {
                    d.paused = p;
                }
            }
            Command::Seek(t) => {
                if let Some(d) = &mut self.deck {
                    d.pos = t;
                    d.spin = None;
                    self.pad.cut();
                    self.ear.jump();
                    self.ear_off_red.jump();
                }
            }
            Command::SpinBack { to, seconds, beat } => {
                if let Some(d) = &mut self.deck
                    && to < d.pos
                {
                    let mut seconds = seconds.max(0.05);
                    if beat > 0.0 {
                        seconds += (to - d.pos - seconds).rem_euclid(beat);
                    }
                    d.spin = Some(Spin { from: d.pos, to, seconds, time: 0.0, speed: 0.0 });
                    self.scratch.iter_mut().for_each(Scratch::release);
                    self.pad.cut();
                    self.ear.jump();
                    self.ear_off_red.jump();
                }
            }
            Command::StemGain { stem, gain } => {
                if let Some(g) = self.asked.get_mut(stem) {
                    *g = gain;
                }
            }
            Command::Scratch { stem, speed } => {
                if let (Some(s), Some(d)) = (self.scratch.get_mut(stem), &self.deck) {
                    match speed {
                        Some(speed) => s.turn(speed, d.pos),
                        None => s.release(),
                    }
                }
            }
            Command::Cuts(cuts) => self.cuts = cuts,
            Command::Freestyle(zone) => self.pad.set(zone, self.rate as f32),
            Command::Tap(at) => self.pad.tap(at, self.rate as f32),
            Command::Effect(setup) => self.rack.set(setup),
            Command::Dial(v) => self.rack.turn(v),
            Command::Sfx { clip, gain, pan, pitch } => {
                if self.voices.len() == MAX_VOICES {
                    let old = self.voices.swap_remove(0);
                    Self::discard(&mut self.trash, Trash::Clip(old.clip));
                }
                let step = clip.rate as f64 / self.rate as f64 * pitch as f64;
                let gain = [gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0)];
                self.voices.push(Voice { clip, pos: 0.0, step, gain });
            }
            Command::Volumes { master, music, sfx } => {
                self.master.target = master;
                self.music.target = music;
                self.sfx.target = sfx;
            }
        }
    }

    /// Fills `out`. `frame` is the device frame number of `out[0]`. Returns the anchor for this block.
    pub fn render(&mut self, out: &mut [[f32; 2]], frame: u64) -> Option<Anchor> {
        while let Ok(c) = self.commands.pop() {
            self.apply(c);
        }
        let dt = 1.0 / self.rate as f64;
        // Full scale in 4 ms, against clicks.
        let ramp = 250.0 / self.rate as f32;
        self.turn_over(out.len() as f64 * dt);
        let anchor = self.deck.as_ref().map(|d| Anchor {
            frame,
            song: d.pos,
            rate: if d.paused { 0.0 } else { d.speed(out.len() as f64 * dt) },
            id: d.id,
        });
        out.fill([0.0; 2]);

        if let Some(d) = &mut self.deck {
            let frames = out.len();
            for (n, o) in out.iter_mut().enumerate() {
                if n % CHUNK == 0 && !d.paused {
                    // Not past the end of the block: the filters would get those frames twice.
                    let count = CHUNK.min(frames - n);
                    d.pull(count as f64 * dt);
                    d.fill(self.rate, count);
                    for (lane, (sc, groove)) in self.scratch.iter_mut().zip(&mut self.grooves).enumerate() {
                        sc.rest((count as f64 * dt) as f32);
                        if sc.heard() {
                            let mut ear = &self.ear;
                            if sc.starts() {
                                // All that is heard now, and always the lane itself.
                                self.under[lane] = self.stem_gain.each_ref().map(|g| g.now);
                                self.under[lane][lane] = 1.0;
                                // Samples belong to the red notes, not under a hand on another lane. But the
                                // drums can be there, with nothing else to scratch.
                                if lane != RED && self.ear_off_red.sure() {
                                    ear = &self.ear_off_red;
                                    self.under[lane][RED] = 0.0;
                                }
                                groove.forget();
                            }
                            let gains = self.under[lane];
                            sc.prepare(groove, ear, self.rate as f64, count, |k, out| d.cut(gains, k, self.rate, out));
                        }
                        if sc.spins() {
                            let mut alone = [0.0; STEM_COUNT];
                            alone[lane] = 1.0;
                            sc.prepare_spin(&mut self.spun[lane], d.pos, self.rate as f64, |k, out| {
                                d.cut(alone, k, self.rate, out)
                            });
                        }
                    }
                    let mut alone = [0.0; STEM_COUNT];
                    alone[RED] = 1.0;
                    self.pad.prepare(d.pos, count, self.rate as f32, |k, out| d.cut(alone, k, self.rate, out));
                    if let Some((old, _)) = d.old.take_if(|o| o.1 <= 0.0) {
                        Self::discard(&mut self.trash, Trash::Music(old));
                    }
                }
                let fade = d.fade.tick(d.fade_step);
                let music = self.music.tick(ramp);
                let out_of_it = self.cuts.as_ref().map(|(stems, cuts)| (stems, cuts.at(d.pos)));
                let gains: [f32; STEM_COUNT] = std::array::from_fn(|i| {
                    let lane = djc_core::Lane::ALL.get(i);
                    let cut = out_of_it.is_some_and(|(s, pos)| s[i] && lane.is_some_and(|&l| !pos.lane_audible(l)));
                    self.stem_gain[i].target = if cut { 0.0 } else { self.asked[i] };
                    self.stem_gain[i].tick(ramp)
                });
                if d.paused {
                    continue;
                }
                self.rack.tick(self.rate as f32);
                // Stems with and without the effect are summed separately.
                let through = self.rack.stems().unwrap_or_default();
                let mut sums = [[0f32; 2]; 2];
                let (mut all, mut off_red) = ([0f32; 2], [0f32; 2]);
                for (i, (gain, through)) in gains.into_iter().zip(through).enumerate() {
                    let mut s = match &d.music.live {
                        Some(_) => d.lanes[i][n % CHUNK],
                        None => d.music.stems[i].as_ref().map_or([0.0; 2], |c| c.sample(d.pos * c.rate as f64)),
                    };
                    if i == RED {
                        s = self.pad.next(s, d.pos, &self.needle, self.rate as f32, ramp);
                    }
                    all = [all[0] + s[0] * gain, all[1] + s[1] * gain];
                    if i != RED {
                        off_red = [off_red[0] + s[0] * gain, off_red[1] + s[1] * gain];
                    }
                    if let Some(sc) = self.scratch.get_mut(i) {
                        sc.listen(s, self.ear.share(self.rate as f32), self.rate as f32);
                        s = sc.follow(s, d.pos, &self.spun[i], &self.needle, self.rate as f32);
                        if sc.heard() {
                            s = sc.next(s, &self.grooves[i], &self.needle, self.rate as f32, ramp);
                        }
                    }
                    let sum = &mut sums[through as usize];
                    *sum = [sum[0] + s[0] * gain, sum[1] + s[1] * gain];
                }
                let [clean, wet] = sums;
                let wet = if d.spin.is_some() { wet } else { self.rack.run(wet, d.pos, self.rate as f32) };
                let sum = [clean[0] + wet[0], clean[1] + wet[1]];
                if d.spin.is_none() && d.brake.is_none() {
                    self.ear.hear(all, d.pos, self.rate as f32);
                    self.ear_off_red.hear(off_red, d.pos, self.rate as f32);
                    // Both have to fit what is heard.
                    self.ear.weigh(sum, self.rate as f32);
                    self.ear_off_red.weigh(sum, self.rate as f32);
                }
                d.spin_level.target = d.spin.as_ref().map_or(1.0, |s| (s.speed.abs() / 0.8).min(0.9) as f32);
                let g = fade * music * d.music.gain * d.spin_level.tick(ramp);
                *o = [sum[0] * g, sum[1] * g];
                if let Some(t) = &mut self.tail {
                    let g = t.level * music * t.music.gain;
                    for (stem, gain) in t.music.stems.iter().zip(t.gains) {
                        let Some(clip) = stem.as_ref().filter(|_| gain > 0.0) else { continue };
                        let s = clip.sample(t.pos * clip.rate as f64);
                        *o = [o[0] + s[0] * gain * g, o[1] + s[1] * gain * g];
                    }
                    t.pos += dt;
                    // Only from the start of the next song on.
                    if d.pos >= 0.0 {
                        t.level = (t.level - t.step).max(0.0);
                    }
                }
                match &d.spin {
                    Some(s) => d.pos += s.speed * dt,
                    None => {
                        let speed = d.brake.as_mut().map_or(1.0, |(speed, less)| {
                            *speed = (*speed - *less).max(0.0);
                            *speed
                        });
                        d.pos += dt * speed;
                        if let Some((from, to)) = d.music.around
                            && d.pos >= to
                            && (from < to || d.pos < from)
                        {
                            d.pos -= to - from;
                        }
                    }
                }
            }
            if d.stopping && d.fade.now <= 0.0 {
                let old = self.deck.take().unwrap();
                Self::discard_deck(&mut self.trash, old);
            }
        }

        if self.tail.as_ref().is_some_and(|t| t.level <= 0.0 || self.deck.is_none()) {
            self.drop_tail();
        }

        let sfx = self.sfx.target;
        let mut i = 0;
        while i < self.voices.len() {
            let v = &mut self.voices[i];
            for o in out.iter_mut() {
                let s = v.clip.sample(v.pos);
                o[0] += s[0] * v.gain[0] * sfx;
                o[1] += s[1] * v.gain[1] * sfx;
                v.pos += v.step;
            }
            if v.pos >= v.clip.frames.len() as f64 {
                let old = self.voices.swap_remove(i);
                Self::discard(&mut self.trash, Trash::Clip(old.clip));
            } else {
                i += 1;
            }
        }
        for o in out.iter_mut() {
            let m = self.master.tick(ramp);
            *o = [soft_clip(o[0] * m), soft_clip(o[1] * m)];
        }
        anchor
    }
}

/// Linear up to 0.8, then approaches 1.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.8 {
        x
    } else if a.is_finite() {
        (0.8 + 0.2 * ((a - 0.8) / 0.2).tanh()).copysign(x)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rig() -> (Mixer, rtrb::Producer<Command>, rtrb::Consumer<Trash>) {
        let (tx, rx) = rtrb::RingBuffer::new(64);
        let (ttx, trx) = rtrb::RingBuffer::new(64);
        (Mixer::new(48_000, rx, ttx), tx, trx)
    }
    /// The value of each sample is its index, to see what was played.
    fn ruler(frames: usize) -> Arc<Clip> {
        Arc::new(Clip { rate: 48_000, frames: (0..frames).map(|i| [i as f32 * 1e-5; 2]).collect() })
    }
    fn music(stem: usize, clip: Arc<Clip>) -> Arc<Music> {
        let mut m = Music { gain: 1.0, ..Default::default() };
        m.stems[stem] = Some(clip);
        Arc::new(m)
    }

    #[test]
    fn plays_sample_exact_and_anchors_each_block() {
        let (mut m, mut tx, _t) = rig();
        assert!(tx.push(Command::Play { id: 1, music: music(0, ruler(48_000)), at: -0.001, fade: 0.0 }).is_ok());
        let mut out = [[0f32; 2]; 100];
        let a = m.render(&mut out, 1000).unwrap();
        assert_eq!((a.frame, a.rate), (1000, 1.0));
        assert!((a.song + 0.001).abs() < 1e-12);
        assert_eq!(out[10], [0.0; 2]);
        assert!((out[58][0] - 10.0 * 1e-5).abs() < 1e-7, "{}", out[58][0]);
        let b = m.render(&mut out, 1100).unwrap();
        assert!((b.song - (100.0 / 48_000.0 - 0.001)).abs() < 1e-9);
    }

    #[test]
    fn loops_go_back_or_skip_ahead() {
        for (around, from, want) in [((0.1, 0.5), 0.499, 0.1), ((0.5, 0.1), 0.099, 0.5)] {
            let (mut m, mut tx, _t) = rig();
            let song = Music { around: Some(around), ..(*music(0, ruler(48_000))).clone() };
            assert!(tx.push(Command::Play { id: 1, music: Arc::new(song), at: from, fade: 0.0 }).is_ok());
            let mut out = [[0f32; 2]; 480];
            m.render(&mut out, 0);
            // 48 frames to the jump, give or take one.
            for (frame, song) in
                [(47, from + 47.0 / 48_000.0), (49, want + 1.0 / 48_000.0), (479, want + 431.0 / 48_000.0)]
            {
                let want = (song * 48_000.0) as f32 * 1e-5;
                assert!((out[frame][0] - want).abs() < 2e-5, "{around:?}, frame {frame}: {} {want}", out[frame][0]);
            }
        }
    }

    #[test]
    fn pause_freezes_and_a_spinback_lands_exactly() {
        for live in [false, true] {
            let (mut m, mut tx, _t) = rig();
            let mut out = [[0f32; 2]; 480];
            let music = if live { live_mix(ruler(480_000), 3) } else { music(3, ruler(480_000)) };
            assert!(tx.push(Command::Play { id: 1, music, at: 5.0, fade: 0.0 }).is_ok());
            assert!(tx.push(Command::Pause(true)).is_ok());
            assert_eq!(m.render(&mut out, 0).unwrap().rate, 0.0);
            assert_eq!(m.render(&mut out, 480).unwrap().song, 5.0);
            assert!(tx.push(Command::Pause(false)).is_ok());
            assert!(tx.push(Command::SpinBack { to: 3.0, seconds: 0.5, beat: 0.0 }).is_ok());
            let (mut slowest, mut fastest, mut before) = (0.0f64, 0.0f64, 5.0);
            for i in 0..50 {
                let a = m.render(&mut out, 960 + i * 480).unwrap();
                assert!(a.rate < 0.0 && a.song <= before, "{a:?}");
                before = a.song;
                fastest = fastest.min(a.rate);
                slowest = if i == 0 { a.rate } else { slowest };
            }
            assert!(slowest > -0.2 && fastest < -5.5, "it gathers speed: {slowest} {fastest}");
            let a = m.render(&mut out, 0).unwrap();
            assert_eq!(a.rate, 1.0);
            assert!((a.song - 3.0).abs() < 1e-6, "{}", a.song);
        }
    }

    #[test]
    fn the_next_song_starts_in_time_while_the_last_one_rings_out() {
        // The first song is on the backing at a steady level, the second counts its frames on green.
        let (mut m, mut tx, mut trash) = rig();
        let flat = |v: f32| Arc::new(Clip { rate: 48_000, frames: vec![[v; 2]; 96_000] });
        let (a, b) = (music(3, flat(0.4)), music(0, ruler(48_000)));
        // Not a whole number of blocks.
        let at = 1.0 + 1234.0 / 48_000.0;
        assert!(tx.push(Command::Play { id: 1, music: a.clone(), at: 1.0, fade: 0.0 }).is_ok());
        assert!(tx.push(Command::Next { id: 2, music: b.clone(), at, fade: 0.1 }).is_ok());
        let (mut all, mut ids, mut out) = (vec![], vec![], [[0f32; 2]; 480]);
        for i in 0..20 {
            ids.push(m.render(&mut out, i * 480).unwrap());
            all.extend(out.iter().map(|o| o[0]));
        }
        assert_eq!((ids[1].id, ids[2].id), (1, 2));
        assert!((ids[2].song - (960.0 - 1234.0) / 48_000.0).abs() < 1e-9, "it waits in time: {}", ids[2].song);
        assert!((ids[2].rate, ids[3].id) == (1.0, 2));
        assert!(all[..1234].iter().all(|v| (v - 0.4).abs() < 1e-6), "the first one goes on until then");
        // Down to nothing over 0.1 s, on top of the second.
        let want = |n: usize| 0.4 * (1.0 - n as f32 / 4800.0).max(0.0) + n as f32 * 1e-5;
        for n in [0, 1, 1000, 2400, 4700, 6000, 8000] {
            assert!((all[1234 + n] - want(n)).abs() < 2e-3, "{n}: {} {}", all[1234 + n], want(n));
        }
        while trash.pop().is_ok() {}
        assert_eq!(Arc::strong_count(&a), 1, "freed on the other side");
    }

    #[test]
    fn a_song_that_is_stopped_or_turned_back_does_not_go_over_to_the_next() {
        let (mut m, mut tx, _t) = rig();
        let mut out = [[0f32; 2]; 480];
        let next = |at| Command::Next { id: 2, music: music(0, ruler(48_000)), at, fade: 1.0 };
        assert!(tx.push(Command::Play { id: 1, music: music(3, ruler(480_000)), at: 5.0, fade: 0.0 }).is_ok());
        assert!(tx.push(next(5.2)).is_ok());
        assert!(tx.push(Command::SpinBack { to: 4.0, seconds: 0.3, beat: 0.0 }).is_ok());
        // It lands at 4 s after 0.3 s, and gets to 5.2 s only then.
        let ids: Vec<u32> = (0..180).map(|i| m.render(&mut out, i * 480).unwrap().id).collect();
        let over = ids.iter().position(|&id| id == 2).unwrap();
        assert!((149..152).contains(&over), "{over}");
        assert!(tx.push(next(1.0)).is_ok());
        assert!(tx.push(Command::Stop { fade: 0.05 }).is_ok());
        assert!((0..100).all(|i| m.render(&mut out, i * 480).is_none_or(|a| a.id == 2)));
        assert!(m.deck.is_none() && m.next.is_none() && m.tail.is_none());
    }

    #[test]
    fn stopped_music_is_freed_off_the_audio_thread() {
        let (mut m, mut tx, mut trash) = rig();
        let song = music(0, ruler(1000));
        assert!(tx.push(Command::Play { id: 1, music: song.clone(), at: 0.0, fade: 0.0 }).is_ok());
        assert!(tx.push(Command::Stop { fade: 0.0 }).is_ok());
        let mut out = [[0f32; 2]; 64];
        m.render(&mut out, 0);
        assert!(m.render(&mut out, 64).is_none());
        assert_eq!(Arc::strong_count(&song), 2);
        drop(trash.pop());
        assert_eq!(Arc::strong_count(&song), 1);
    }

    #[test]
    fn it_goes_round_without_a_gap() {
        let (mut m, mut tx, _t) = rig();
        let mut song = (*music(0, ruler(48_000))).clone();
        song.around = Some((0.1, 0.5));
        assert!(tx.push(Command::Play { id: 1, music: Arc::new(song), at: 0.49, fade: 0.0 }).is_ok());
        let mut out = [[0f32; 2]; 960];
        m.render(&mut out, 0);
        let index = |o: [f32; 2]| (o[0] / 1e-5).round() as i32;
        assert_eq!((index(out[479]), index(out[480]), index(out[481])), (23_999, 4_800, 4_801));
        assert!((m.render(&mut out, 960).unwrap().song - 0.11).abs() < 1e-9);
    }

    #[test]
    fn a_hand_stops_the_record() {
        let (mut m, mut tx, _t) = rig();
        assert!(tx.push(Command::Play { id: 1, music: music(0, ruler(96_000)), at: 0.5, fade: 0.0 }).is_ok());
        assert!(tx.push(Command::Brake { seconds: 0.1 }).is_ok());
        let mut out = [[0f32; 2]; 2400];
        m.render(&mut out, 0);
        // 50 ms at a mean speed of 0.75.
        let half = m.render(&mut out, 2400).unwrap();
        assert!((half.song - 0.5375).abs() < 1e-4 && (half.rate - 0.5).abs() < 1e-3, "{half:?}");
        assert!(m.render(&mut out, 4800).is_none_or(|a| a.rate < 1e-3));
        assert!(m.render(&mut out, 7200).is_none(), "the record is put away");
    }

    #[test]
    fn a_live_mix_changes_without_stopping() {
        let (mut m, mut tx, mut trash) = rig();
        let version = |value: f32| {
            let clip = Arc::new(Clip { rate: 48_000, frames: vec![[value; 2]; 48_000] });
            let piece = crate::Piece {
                audio: clip,
                lane: 0,
                start: 0.0,
                end: 48_000.0,
                offset: 0.0,
                speed: 1.0,
                gain: 1.0,
                fade_in: (0.0, 0.0),
                fade_out: (48_000.0, 0.0),
            };
            let plan = Plan {
                rate: 48_000,
                length: 48_000.0,
                strips: vec![crate::Strip { gain: 1.0, pieces: vec![piece], ..Default::default() }],
                ..Default::default()
            };
            Arc::new(Music { gain: 1.0, live: Some(Arc::new(plan)), ..Default::default() })
        };
        let (a, b) = (version(0.5), version(0.1));
        let mut out = [[0f32; 2]; 480];
        assert!(tx.push(Command::Play { id: 1, music: a.clone(), at: 0.1, fade: 0.0 }).is_ok());
        m.render(&mut out, 0);
        assert!((out[400][0] - 0.5).abs() < 1e-6);
        assert!(tx.push(Command::Swap(b)).is_ok());
        assert!((m.render(&mut out, 480).unwrap().song - 0.11).abs() < 1e-9);
        assert!(out.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 0.003), "no click");
        assert!((out[400][0] - 0.1).abs() < 1e-6);
        m.render(&mut out, 960);
        while trash.pop().is_ok() {}
        assert_eq!(Arc::strong_count(&a), 1);
    }

    #[test]
    fn the_beat_goes_on_after_a_spinback() {
        let (mut m, mut tx, _t) = rig();
        let mut out = [[0f32; 2]; 480];
        // Four beats of 0.48 s back.
        assert!(tx.push(Command::Play { id: 1, music: music(3, ruler(480_000)), at: 5.03, fade: 0.0 }).is_ok());
        assert!(tx.push(Command::SpinBack { to: 5.0 - 4.0 * 0.48, seconds: 0.45, beat: 0.48 }).is_ok());
        let landed = (0..200).find_map(|i| {
            let a = m.render(&mut out, i * 480).unwrap();
            (a.rate == 1.0).then_some((i as f64 * 0.01, a.song))
        });
        let (after, song) = landed.unwrap();
        // Without a rewind the song would be here, and the beat is the same.
        let beats = (5.03 + after - song) / 0.48;
        assert!((0.45..0.95).contains(&after), "{after}");
        assert!((beats - beats.round()).abs() * 0.48 < 0.011, "{after} {song}");
    }

    fn live_mix(audio: Arc<Clip>, lane: usize) -> Arc<Music> {
        let length = audio.frames.len() as f64;
        let piece = crate::Piece {
            audio,
            lane,
            start: 0.0,
            end: length,
            offset: 0.0,
            speed: 1.0,
            gain: 1.0,
            fade_in: (0.0, 0.0),
            fade_out: (length, 0.0),
        };
        let strips = vec![crate::Strip { gain: 1.0, pieces: vec![piece], ..Default::default() }];
        let plan = Plan { rate: 48_000, length, strips, ..Default::default() };
        Arc::new(Music { gain: 1.0, live: Some(Arc::new(plan)), ..Default::default() })
    }

    fn tone(hz: f32, level: f32) -> Arc<Clip> {
        let wave = |i: usize| (i as f32 * hz / 48_000.0).fract() * std::f32::consts::TAU;
        Arc::new(Clip { rate: 48_000, frames: (0..240_000).map(|i| [wave(i).sin() * level; 2]).collect() })
    }
    /// Plays the music in blocks, with a command before each. Returns everything heard.
    /// Like [`play_by_hand`], without the song that stays under the scratch.
    fn perform(music: Arc<Music>, at: f64, blocks: usize, hand: impl Fn(usize) -> Option<Option<f32>>) -> Vec<f32> {
        play_by_hand(music, at, blocks, 0.0, hand)
    }
    fn play_by_hand(
        music: Arc<Music>,
        at: f64,
        blocks: usize,
        stay: f32,
        hand: impl Fn(usize) -> Option<Option<f32>>,
    ) -> Vec<f32> {
        let (mut m, mut tx, _t) = rig();
        m.scratch.iter_mut().for_each(|s| s.stay = stay);
        assert!(tx.push(Command::Play { id: 1, music, at, fade: 0.0 }).is_ok());
        let (mut all, mut out) = (vec![], [[0f32; 2]; 480]);
        for i in 0..blocks {
            if let Some(speed) = hand(i) {
                assert!(tx.push(Command::Scratch { stem: 0, speed }).is_ok());
            }
            m.render(&mut out, i as u64 * 480);
            all.extend(out.iter().map(|o| o[0]));
        }
        all
    }
    /// Strength of a pitch.
    fn strength(s: &[f32], hz: f32) -> f32 {
        let turn = |i: usize| i as f32 * hz / 48_000.0 * std::f32::consts::TAU;
        let window = |i: usize| 1.0 - (i as f32 / s.len() as f32 * std::f32::consts::TAU).cos();
        let sum = |f: fn(f32) -> f32| s.iter().enumerate().map(|(i, v)| v * window(i) * f(turn(i))).sum::<f32>();
        sum(f32::sin).hypot(sum(f32::cos)) * 2.0 / s.len() as f32
    }
    fn pitch(s: &[f32]) -> f32 {
        let all = (40..1600).map(|hz| hz as f32 * 2.0);
        all.max_by(|&a, &b| strength(s, a).total_cmp(&strength(s, b))).unwrap()
    }
    fn power(s: &[f32]) -> f32 {
        (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
    }
    /// The largest bend between three samples, which a click makes far larger than any tone.
    fn roughest(s: &[f32]) -> f32 {
        s.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn the_pitch_follows_the_hand() {
        for of in [|c| music(0, c), |c| live_mix(c, 0)] as [fn(Arc<Clip>) -> Arc<Music>; 2] {
            for speed in [0.25, 0.5, 1.6, -0.5, -0.7] {
                let heard = perform(of(tone(1000.0, 0.3)), 2.0, 60, |i| (i == 5).then_some(Some(speed)));
                // Fast hands are slowed down.
                let speed: f32 = if speed > 1.5 { 1.015 } else { speed };
                let p = pitch(&heard[16_000..24_000]);
                assert!((p - 1000.0 * speed.abs()).abs() <= 4.0, "{speed}: {p}");
                let level = power(&heard[16_000..24_000]) / power(&heard[..2400]);
                assert!((0.1..1.0).contains(&level), "{speed}: level {level}");
            }
        }
    }

    #[test]
    fn a_pulled_record_plays_backwards() {
        // A pitch that rises with time falls when pulled back.
        let mut phase = 0.0f32;
        let rising = (0..240_000)
            .map(|i| {
                phase += (400.0 + i as f32 / 240_000.0 * 2000.0) / 48_000.0;
                [(phase.fract() * std::f32::consts::TAU).sin() * 0.3; 2]
            })
            .collect();
        let clip = Arc::new(Clip { rate: 48_000, frames: rising });
        for m in [music(0, clip.clone()), live_mix(clip, 0)] {
            let heard = perform(m, 3.0, 110, |i| (i == 0).then_some(Some(-0.7)));
            let (early, late) = (pitch(&heard[4800..9600]), pitch(&heard[43_200..48_000]));
            assert!((early - late - 157.0).abs() < 20.0, "{early} {late}");
        }
    }

    #[test]
    fn a_scratch_makes_no_clicks_and_ends_in_time() {
        // Down, back and forth, held still, and let go.
        let hand = |i: usize| match i {
            0..20 => None,
            100 => Some(None),
            90..100 => Some(Some(0.0)),
            20..90 => Some(Some(if (i / 8) & 1 == 0 { 1.6 } else { -1.6 })),
            _ => None,
        };
        for of in [|c| music(0, c), |c| live_mix(c, 0)] as [fn(Arc<Clip>) -> Arc<Music>; 2] {
            let heard = perform(of(tone(500.0, 0.3)), 1.0, 180, hand);
            let plain = perform(of(tone(500.0, 0.3)), 1.0, 180, |_| None);
            let worst = roughest(&heard);
            assert!(worst < 0.015, "{worst}");
            assert!(power(&heard[46_000..47_900]) < 0.003, "silent at rest: {}", power(&heard[46_000..47_900]));
            // It takes 0.4 s to get up to speed, and then nothing is left of it.
            let off = heard[67_500..].iter().zip(&plain[67_500..]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off < 1e-5, "back in time: {off}");
        }
    }

    #[test]
    fn a_record_that_is_let_go_gets_up_to_speed() {
        for of in [|c| music(0, c), |c| live_mix(c, 0)] as [fn(Arc<Clip>) -> Arc<Music>; 2] {
            // Held still until 0.5 s.
            let heard = perform(of(tone(1000.0, 0.3)), 1.0, 100, |i| match i {
                10..50 => Some(Some(0.0)),
                50 => Some(None),
                _ => None,
            });
            let at = |ms: usize| pitch(&heard[24_000 + ms * 48..24_000 + (ms + 40) * 48]);
            let rise = [60, 140, 240, 340].map(at);
            assert!(rise.is_sorted() && rise[0] < 700.0 && rise[3] > 970.0, "{rise:?}");
            assert!((at(420) - 1000.0).abs() < 30.0);
        }
    }

    #[test]
    fn a_silent_lane_can_still_be_scratched() {
        // Lane 0 is silent, the beats are on lane 3.
        for of in [|c| music(3, c), |c| live_mix(c, 3)] as [fn(Arc<Clip>) -> Arc<Music>; 2] {
            let song = perform(of(beats()), 1.0, 60, |_| None);
            let heard = perform(of(beats()), 1.0, 60, |i| (i >= 10).then(|| rubbing(i - 10)));
            let more: Vec<f32> = heard.iter().zip(&song).map(|(a, b)| a - b).collect();
            assert!(power(&more[..4800]) < 1e-9);
            let level = power(&more[4800..]) / power(&song);
            assert!((0.05..0.5).contains(&level), "{level}");
        }
    }

    #[test]
    fn a_held_note_is_scratched_with_the_last_drum_hit() {
        // Half a second after the only hit, which was on another lane.
        let noise = noise();
        let mut drums = Clip { rate: 48_000, frames: vec![[0.0; 2]; 240_000] };
        (0..4800).for_each(|i| drums.frames[48_000 + i] = [noise[i] * 0.5 * (-(i as f32) / 1500.0).exp(); 2]);
        let mut m = (*music(0, tone(300.0, 0.2))).clone();
        m.stems[3] = Some(Arc::new(drums));
        let heard = perform(Arc::new(m), 0.5, 200, |i| (i >= 100).then(|| rubbing(i - 100)));
        let bright =
            |s: &[f32]| s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / (s.len() as f32 * power(s).powi(2));
        let (note, scratch) = (bright(&heard[40_000..47_000]), bright(&heard[48_000..60_000]));
        assert!(scratch > note * 4.0, "{note} {scratch}");
    }

    /// From -1 to 1.
    fn noise() -> Vec<f32> {
        let mut seed = 1u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        (0..24_000).map(|_| next()).collect()
    }
    /// A short beat every half second on top of a tone.
    fn beats() -> Arc<Clip> {
        beats_over(0.1)
    }
    fn beats_over(level: f32) -> Arc<Clip> {
        let noise = noise();
        let mut clip = (*tone(700.0, level)).clone();
        for (i, f) in clip.frames.iter_mut().enumerate() {
            let t = (i % 24_000) as f32 / 48_000.0;
            *f = f.map(|v| v + noise[i % noise.len()] * 0.5 * (-t * 30.0).exp());
        }
        Arc::new(clip)
    }
    /// Back and forth, eight strokes a second.
    fn rubbing(i: usize) -> Option<f32> {
        Some(if (i / 12).is_multiple_of(2) { 1.8 } else { -1.5 })
    }

    #[test]
    fn a_freestyle_plays_its_start_with_every_tap() {
        // On red: a rising tone from 1.0 to 1.2 s, and another one from 2 s on. The zone is from 1 to 2 s.
        let mut clip = (*tone(1000.0, 0.3)).clone();
        for (i, f) in clip.frames.iter_mut().enumerate() {
            let t = i as f32 / 48_000.0;
            let level = if (1.0..1.2).contains(&t) { t - 0.9 } else { (t >= 2.0) as u8 as f32 };
            *f = f.map(|v| v * level);
        }
        let clip = Arc::new(clip);
        for of in [|c| music(RED, c), |c| live_mix(c, RED)] as [fn(Arc<Clip>) -> Arc<Music>; 2] {
            // Blocks of 10 ms from 0.8 s on. `taps` are the block they are sent in, and for when.
            let play = |taps: &[(usize, Option<f64>)]| {
                let (mut m, mut tx, _t) = rig();
                assert!(tx.push(Command::Play { id: 1, music: of(clip.clone()), at: 0.8, fade: 0.0 }).is_ok());
                assert!(tx.push(Command::Freestyle(Some((1.0, 2.0)))).is_ok());
                let (mut all, mut out) = (vec![], [[0f32; 2]; 480]);
                for i in 0..150 {
                    taps.iter().filter(|t| t.0 == i).for_each(|t| assert!(tx.push(Command::Tap(t.1)).is_ok()));
                    m.render(&mut out, i as u64 * 480);
                    all.extend(out.iter().map(|o| o[0]));
                }
                all
            };
            let part = |s: &[f32], from: f64, to: f64| {
                power(&s[((from - 0.8) * 48e3).round() as usize..((to - 0.8) * 48e3).round() as usize])
            };
            let song = play(&[]);
            assert!(part(&song, 0.8, 2.0) < 1e-4, "nothing without a tap: {}", part(&song, 0.8, 2.0));
            assert!(part(&song, 2.0, 2.2) > 0.2, "then the song goes on");

            // On the beat although it is sent early, now, and one that ends the one before.
            let heard = play(&[(30, Some(1.25)), (70, None), (78, None)]);
            assert!(part(&heard, 1.0, 1.24) < 1e-4 && part(&heard, 1.46, 1.49) < 1e-4);
            let first = heard.iter().position(|v| v.abs() > 0.004).unwrap() as f64 / 48e3 + 0.8;
            assert!((first - 1.25).abs() < 0.003, "{first}");
            let whole = part(&heard, 1.25, 1.45);
            assert!((whole - part(&clip.frames.iter().map(|f| f[0]).collect::<Vec<_>>(), 1.8, 2.0)).abs() < 0.004);
            // The tone rises, so it is quieter again after another tap.
            let (before, after) = (part(&heard, 1.56, 1.578), part(&heard, 1.59, 1.61));
            assert!(after < before * 0.75, "{before} {after}");
            // The song after the zone starts with a kink of its own.
            let zone = &heard[..(1.15 * 48e3) as usize];
            assert!(roughest(zone) < 0.015, "no clicks: {}", roughest(zone));
        }
    }

    #[test]
    fn a_sample_on_red_is_not_scratched_but_drums_are() {
        // On every beat, for a tenth of a second: a tone on red, and with it a drum on the backing or not.
        let blip = |hz: f32, level: f32| {
            let mut clip = (*tone(hz, level)).clone();
            clip.frames.iter_mut().enumerate().filter(|(i, _)| i % 24_000 >= 4800).for_each(|(_, f)| *f = [0.0; 2]);
            Arc::new(clip)
        };
        let heard = |drums: usize| {
            let mut m = (*music(0, tone(300.0, 0.1))).clone();
            m.stems[RED] = Some(blip(1000.0, 0.4));
            let mut both = (*beats_over(0.0)).clone();
            if drums == RED {
                both.frames
                    .iter_mut()
                    .zip(&blip(1000.0, 0.4).frames)
                    .for_each(|(a, b)| *a = [a[0] + b[0], a[1] + b[1]]);
            }
            m.stems[drums] = Some(Arc::new(both));
            // Between two beats, so red itself is silent. A push at half the speed.
            let all = perform(Arc::new(m), 0.5, 80, |i| (i >= 67).then_some(Some(0.5)));
            strength(&all[67 * 480 + 480..67 * 480 + 4800], 500.0)
        };
        let (sample, drums) = (heard(3), heard(RED));
        assert!(sample < drums * 0.1 && drums > 0.02, "{sample} {drums}");
    }

    #[test]
    fn a_scratch_is_as_loud_as_its_lane_and_gets_quieter() {
        for of in [|c| music(0, c), |c| live_mix(c, 0)] as [fn(Arc<Clip>) -> Arc<Music>; 2] {
            let song = perform(of(beats()), 0.0, 100, |_| None);
            let heard = perform(of(beats()), 0.0, 300, |i| (i >= 101).then(|| rubbing(i - 101)));
            let lane = power(&song[..96_000.min(song.len())]);
            let (first, later) = (power(&heard[48_480..60_000]) / lane, power(&heard[96_000..144_000]) / lane);
            assert!((0.15..0.6).contains(&first) && (0.08..0.4).contains(&later), "{first} {later}");
            assert!(later < first);
        }
    }

    #[test]
    fn the_song_goes_on_under_a_scratch_and_is_muffled() {
        // A low tone and a high one, and nothing else to scratch.
        for (hz, least, most) in [(200.0, 0.6, 0.75), (5000.0, 0.0, 0.2)] {
            let of = || music(0, tone(hz, 0.3));
            let song = play_by_hand(of(), 1.0, 60, 0.7, |_| None);
            // Slow strokes, whose own tone is elsewhere.
            let heard = play_by_hand(of(), 1.0, 60, 0.7, |i| (i == 10).then_some(Some(0.5)));
            let left = strength(&heard[19_200..28_800], hz) / strength(&song[19_200..28_800], hz);
            assert!((least..most).contains(&left), "{hz}: {left}");
            // Held still, all of its tones are there.
            let still = play_by_hand(of(), 1.0, 60, 0.7, |i| (i == 10).then_some(Some(0.0)));
            let left = strength(&still[19_200..28_800], hz) / strength(&song[19_200..28_800], hz);
            assert!((0.6..0.8).contains(&left), "{hz} at rest: {left}");
        }
    }

    #[test]
    fn a_quiet_song_is_scratched_more_softly() {
        let at = |level: f32| {
            let mut clip = (*beats()).clone();
            clip.frames.iter_mut().for_each(|f| *f = f.map(|v| v * level));
            let m = music(0, Arc::new(clip));
            let song = perform(m.clone(), 0.0, 200, |_| None);
            let heard = perform(m, 0.0, 200, |i| (i >= 101).then(|| rubbing(i - 101)));
            power(&heard[48_480..96_000]) / power(&song[..48_000])
        };
        let (loud, soft, faint) = (at(2.5), at(0.3), at(0.03));
        assert!(soft < loud * 0.7, "{loud} {soft}");
        assert!(faint > soft * 0.3, "it does not disappear: {soft} {faint}");
    }

    #[test]
    fn every_stroke_starts_on_the_beat() {
        // The hand comes down 50 ms after the beat at 1 s, which is a burst of noise.
        const DOWN: usize = 15;
        for of in [|c| music(0, c), |c| live_mix(c, 0)] as [fn(Arc<Clip>) -> Arc<Music>; 2] {
            let heard = perform(of(beats_over(0.0)), 0.9, 115, |i| (i >= DOWN).then(|| rubbing(i - DOWN)));
            for push in [0, 24, 48, 72] {
                let from = (DOWN + push) * 480;
                // It fades in for 20 ms.
                let (start, end) = (power(&heard[from + 720..from + 2160]), power(&heard[from + 3600..from + 5040]));
                assert!(start > end * 1.5, "push at {push}: {start} {end}");
            }
        }
    }

    #[test]
    fn a_flick_of_the_crossfader_is_heard_at_once() {
        let (mut m, mut tx, _t) = rig();
        assert!(tx.push(Command::Play { id: 1, music: music(0, tone(300.0, 0.3)), at: 0.0, fade: 0.0 }).is_ok());
        let mut out = vec![[0f32; 2]; 4800];
        let mut heard = vec![];
        for gain in [1.0, 0.0, 1.0] {
            assert!(tx.push(Command::StemGain { stem: 0, gain }).is_ok());
            m.render(&mut out, 0);
            heard.extend(out.iter().map(|o| o[0]));
        }
        assert!(power(&heard[4800 + 240..9600]) < 1e-6, "gone within 5 ms");
        assert!(power(&heard[9600 + 240..]) > 0.2, "and back");
        assert!(roughest(&heard) < 0.01);
    }

    #[test]
    fn a_crossfade_known_in_advance_is_made_to_the_sample() {
        let (mut m, mut tx, _t) = rig();
        let flat = |v: f32| Some(Arc::new(Clip { rate: 48_000, frames: vec![[v; 2]; 48_000] }));
        let music = Arc::new(Music { gain: 1.0, stems: [flat(0.1), None, flat(0.4), None], ..Default::default() });
        // Over to the right for 1/32 beat.
        let spike = djc_core::Spike { tick: 480, pos: djc_core::FaderPos::Right, len: 15 };
        let chart = djc_core::Chart { spikes: vec![spike], ..Default::default() };
        let chart = chart.compile(&djc_core::TempoMap::constant(120.0, 0.0)).unwrap();
        let cuts = Some(([true; STEM_COUNT], chart.cuts(0.45, 0.75)));
        assert!(tx.push(Command::Play { id: 1, music, at: 0.45, fade: 0.0 }).is_ok());
        assert!(tx.push(Command::Cuts(cuts)).is_ok());
        // One long block, as after a slow frame.
        let mut out = vec![[0f32; 2]; 9600];
        m.render(&mut out, 0);
        let ms = |t: f64| out[((t - 0.45) * 48_000.0) as usize][0];
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(near(ms(0.4995), 0.5) && near(ms(0.5045), 0.4), "{} {}", ms(0.4995), ms(0.5045));
        assert!(near(ms(0.515), 0.4) && near(ms(0.5201), 0.5), "{} {}", ms(0.515), ms(0.5201));
    }

    #[test]
    fn output_never_exceeds_full_scale() {
        let (mut m, mut tx, _t) = rig();
        let loud = Arc::new(Clip { rate: 48_000, frames: vec![[1.0, -1.0]; 256] });
        for _ in 0..20 {
            assert!(tx.push(Command::Sfx { clip: loud.clone(), gain: 1.0, pan: 0.0, pitch: 1.0 }).is_ok());
        }
        let mut out = [[0f32; 2]; 256];
        m.render(&mut out, 0);
        assert!(out.iter().flatten().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn an_effect_changes_only_its_own_stems() {
        let (mut m, mut tx, _t) = rig();
        let flat = |v: f32| Some(Arc::new(Clip { rate: 48_000, frames: vec![[v; 2]; 48_000] }));
        let song = Music { gain: 1.0, stems: [flat(0.1), None, flat(0.4), None], ..Default::default() };
        let setup =
            EffectSetup { effect: djc_core::Effect::Stutter, stems: [false, false, true, false], grid: 0.0, beat: 0.5 };
        for c in [
            Command::Play { id: 1, music: Arc::new(song), at: 0.0, fade: 0.0 },
            Command::Effect(Some(setup)),
            Command::Dial(0.9),
        ] {
            assert!(tx.push(c).is_ok());
        }
        let mut out = vec![[0f32; 2]; 24_000];
        m.render(&mut out, 0);
        let late = out[12_000..].iter().map(|s| s[0]);
        assert!((late.clone().fold(1.0, f32::min) - 0.1).abs() < 0.01, "blue is chopped, green goes on");
        assert!((late.fold(0.0, f32::max) - 0.5).abs() < 0.01);
    }

    #[test]
    fn filter_sweep_stays_stable() {
        let (mut m, mut tx, _t) = rig();
        let noise = Arc::new(Clip {
            rate: 48_000,
            frames: (0..48_000u32)
                .map(|i| [(i.wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0 - 0.5; 2])
                .collect(),
        });
        assert!(tx.push(Command::Play { id: 1, music: music(1, noise), at: 0.0, fade: 0.0 }).is_ok());
        assert!(
            tx.push(Command::Effect(Some(EffectSetup {
                effect: djc_core::Effect::Filter,
                stems: [true; 4],
                grid: 0.0,
                beat: 0.5
            })))
            .is_ok()
        );
        let mut out = [[0f32; 2]; 128];
        for i in 0..300u64 {
            _ = tx.push(Command::Dial(((i as f32) * 0.7).sin()));
            m.render(&mut out, i * 128);
            assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0));
        }
    }
}
