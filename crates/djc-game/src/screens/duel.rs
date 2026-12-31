//! Two players side by side on one song, or one against the computer.

use super::decks::{power_color, power_name};
use super::play::*;
use super::{DuelResults, List, SettingsScreen};
use crate::app::{Cx, Finished, Go, Loading, Nav, Screen, load_music};
use crate::highway::palette::TEAMS;
use crate::highway::{Highway, Team};
use crate::knob::Knob;
use crate::look;
use crate::pads::Pads;
use crate::rub;
use crate::street::{DIVE, NIGHT, Night, Spot};
use crate::theme;
use crate::tower::Tower;
use djc_audio::Music;
use djc_core::battle::{self, Mode};
use djc_core::{Action, Battle, Clash, Compiled, Difficulty, Event as Judged, Input, Lane, Power, Rival};
use djc_input::{Button, Event, Hand, Hands, Kind, Source};
use djc_platform::host_time;
use djc_song::Song;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, Vec2, rgb, rgba, vec2};
use std::sync::Arc;

/// Where the middle of each record is, and how large it is compared to that of a single player.
const CENTER: [f32; 2] = [492.0, 1378.0];
const SCALE: f32 = 0.865;
/// A stem that only one of its two players is keeping up.
const HALF: f32 = 0.6;

/// Who sits at a turntable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// Whatever is connected.
    Any,
    Device(Source),
    /// 0 is the weakest and 1 the strongest.
    Cpu(f32),
}

impl Control {
    pub fn human(self) -> bool {
        !matches!(self, Self::Cpu(_))
    }
    fn hears(self, source: Source) -> bool {
        match self {
            Self::Any => true,
            Self::Device(own) => own == source,
            Self::Cpu(_) => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Player {
    pub name: String,
    pub difficulty: Difficulty,
    pub control: Control,
    /// Only counts in the mode for them.
    pub power: Option<Power>,
}

#[derive(Clone, Debug)]
pub struct Setup {
    pub mode: Mode,
    pub players: [Player; 2],
}

impl Setup {
    fn power(&self, who: usize) -> Option<Power> {
        self.players[who].power.filter(|_| self.mode == Mode::PowerDecks)
    }
    /// How fast the notes of a player come.
    fn speed(&self, cx: &Cx, who: usize) -> f32 {
        cx.settings.lane_speed * self.power(who).map_or(1.0, Power::speed)
    }
}

struct Popup {
    text: String,
    /// Percentages of both players.
    share: Option<[String; 2]>,
    t: Timeline,
}

/// One player and their record.
struct Seat {
    chart: Arc<Compiled>,
    highway: Highway,
    hand: Hand,
    scratched: [bool; 3],
    rival: Option<Rival>,
    popup: Option<Popup>,
    streak: u32,
}

enum State {
    Loading(Loading),
    Playing,
    Paused {
        list: List,
        t: Timeline,
        why: Option<&'static str>,
    },
    CountIn(f32),
    /// Seconds since it was decided.
    Over(f32),
    Failed(String),
}

pub struct Duel {
    song: Song,
    setup: Setup,
    battle: Battle,
    seats: [Seat; 2],
    marks: Vec<f64>,
    tower: Tower,
    state: State,
    away: bool,
    music: Option<Arc<Music>>,
    spin: Option<SpinBack>,
    gains: [f32; 4],
    cuts: Option<([bool; 4], djc_core::Cuts)>,
    /// Stems that somebody scratches.
    driven: [bool; 3],
    pads: Pads,
    knob: Knob,
    /// The player whose dial is heard.
    dial: Option<usize>,
    intro: Timeline,
    dive: Option<f32>,
    landed: bool,
    view: f64,
    night: Night,
    seed: u64,
}

/// How many percent of the notes the computer hits at a level.
fn percent(level: f32) -> f32 {
    70.0 + 44.0 * level - 18.0 * level * level
}

impl Seat {
    fn new(cx: &Cx, song: &Song, setup: &Setup, who: usize, chart: &Arc<Compiled>, marks: &[f64], seed: u64) -> Self {
        let player = &setup.players[who];
        let mut highway = Highway::new(chart.clone());
        highway.speed = setup.speed(cx, who);
        highway.flipped = cx.settings.input.flipped;
        highway.team = Some(Team { who, ..Default::default() });
        // The last one is the end of the song.
        highway.marks = if setup.mode.checkpoints() { marks[..marks.len() - 1].to_vec() } else { vec![] };
        let rival = match player.control {
            Control::Cpu(level) => {
                // People were recorded as the second player, in the mode that a mix is made for.
                let fits = who == 1 && song.is_battle_mix() == (setup.mode == Mode::DjBattle);
                let recording = fits.then(|| song.recording(player.difficulty, level)).flatten();
                let presses = recording.as_ref().map(|r| &r.presses[..]);
                Some(Rival::new(who, chart, percent(level), presses, seed + who as u64))
            }
            _ => None,
        };
        Self {
            chart: chart.clone(),
            highway,
            hand: Hand::default(),
            scratched: [false; 3],
            rival,
            popup: None,
            streak: 0,
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.popup = Some(Popup { text: text.into(), share: None, t: Timeline::default() });
    }
}

impl Duel {
    /// Fails if a chart cannot be read.
    pub fn new(cx: &mut Cx, song: &Song, setup: Setup) -> anyhow::Result<Self> {
        let mut charts = [song.chart(setup.players[0].difficulty)?, song.chart(setup.players[1].difficulty)?];
        if setup.mode != Mode::DjBattle {
            charts.iter_mut().for_each(|c| c.turns.clear());
        }
        let [a, b] = &charts;
        let (compiled, marks) = battle::prepare([a, b], &song.file.tempo).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(compiled.iter().all(|c| !c.notes.is_empty()), "this mix has nothing to play");
        let seed = if cx.offline { 5 } else { (host_time() * 1000.0) as u64 };
        let seats = [0, 1].map(|who| Seat::new(cx, song, &setup, who, &compiled[who], &marks, seed));
        cx.audio.brake(0.55);
        Ok(Self {
            battle: Self::battle(&setup, &seats, &marks),
            night: Night::new(&seats[0].chart.tempo, seats[0].chart.end),
            state: State::Loading(load_music(song, Some(setup.players[0].difficulty), cx.audio.sample_rate())),
            song: song.clone(),
            setup,
            seats,
            marks,
            tower: Tower::default(),
            away: false,
            music: None,
            spin: None,
            gains: [1.0; 4],
            cuts: None,
            driven: [false; 3],
            pads: Pads::default(),
            knob: Knob::default(),
            dial: None,
            intro: Timeline::default(),
            dive: None,
            landed: false,
            view: -LEAD_IN,
            seed,
        })
    }

    fn battle(setup: &Setup, seats: &[Seat; 2], marks: &[f64]) -> Battle {
        let charts = seats.each_ref().map(|s| s.chart.clone());
        let difficulties = setup.players.each_ref().map(|p| p.difficulty);
        Battle::new(setup.mode, charts, difficulties, [setup.power(0), setup.power(1)], marks.to_vec())
    }

    fn restart(&mut self, cx: &mut Cx) {
        self.seed += 7;
        for who in 0..2 {
            let chart = self.seats[who].chart.clone();
            self.seats[who] = Seat::new(cx, &self.song, &self.setup, who, &chart, &self.marks, self.seed);
        }
        self.battle = Self::battle(&self.setup, &self.seats, &self.marks);
        (self.tower, self.spin, self.dive) = (Tower::default(), None, None);
        self.start(cx, LEAD_IN);
    }

    fn start(&mut self, cx: &mut Cx, lead: f64) {
        let Some(music) = &self.music else { return };
        if !self.song.on_disc() {
            self.seats.iter_mut().for_each(|s| s.highway.mix_cues(music, false));
        }
        (self.gains, self.cuts, self.driven, self.dial) = ([1.0; 4], None, [false; 3], None);
        (self.knob, self.pads) = (Knob::default(), Pads::default());
        for stem in 0..3 {
            cx.audio.scratch(stem, None);
        }
        // With the player who begins.
        let starts = self.seats.each_ref().map(|s| playback_start(&s.chart, self.song.on_disc(), lead));
        let (at, fade) = if starts[1].0 < starts[0].0 { starts[1] } else { starts[0] };
        self.view = at;
        cx.audio.play(music.clone(), at, fade);
        cx.audio.stem_gains(self.gains);
        self.state = State::Playing;
        self.find_faders(cx, at);
    }

    /// The crossfaders may have been moved while no input was processed.
    fn find_faders(&mut self, cx: &Cx, time: f64) {
        for who in 0..2 {
            let zone = match self.setup.players[who].control {
                Control::Any => cx.fader,
                Control::Device(source) => cx.fader_of(source),
                Control::Cpu(_) => continue,
            };
            self.battle.input(who, Input { time, action: Action::Fader(zone) });
        }
    }

    fn heard(&self, cx: &Cx, host: f64) -> f64 {
        cx.audio.clock().at(host) - cx.settings.audio_offset as f64 / 1000.0
    }

    fn pause(&mut self, cx: &mut Cx, why: Option<&'static str>) {
        if matches!(self.state, State::Playing | State::CountIn(_)) {
            cx.audio.set_paused(true);
            self.state = State::Paused { list: List::new(PAUSE_ROWS.len()), t: Timeline::default(), why };
        }
    }

    fn act(&mut self, cx: &Cx, who: usize, host: f64, action: Action) {
        // Nothing counts while the record spins back. What the other player does is still remembered.
        if self.spin.is_none() || self.battle.is_locked(who) {
            let time = self.heard(cx, host);
            self.battle.input(who, Input { time, action });
        }
    }

    /// `deck` as for a single player.
    fn platter(&mut self, cx: &mut Cx, who: usize, raw: i32, time: f64, deck: bool) {
        let turned = self.seats[who].hand.read(raw, time);
        if self.spin.is_some() || self.battle.is_locked(who) {
            self.seats[who].hand.scratched();
            return;
        }
        if turned != 0 || raw == 0 {
            self.act(cx, who, time, Action::Motion(turned));
        }
        let session = &self.battle.sides[who];
        let seat = &mut self.seats[who];
        if let Some(n) = rub::scratching(session)
            && turned != 0
        {
            seat.scratched[n.lane.index()] = true;
            seat.highway.platter(session);
        }
        if !deck || scratch_near(session) || self.battle.rewind() != Some(who) {
            seat.hand.scratched();
        } else if seat.hand.threw_back() {
            self.act(cx, who, time, Action::Rewind);
        }
    }

    fn react(&mut self, cx: &mut Cx) {
        let events: Vec<(usize, Judged)> = self.battle.drain_events().collect();
        for (who, e) in events {
            let human = self.setup.players[who].control.human();
            let seat = &mut self.seats[who];
            seat.highway.event(&e);
            // A computer's misses would sound like one's own.
            if human {
                cx.play_event(&e);
            }
            let streak = self.battle.sides[who].streak();
            if streak / 50 > seat.streak / 50 {
                seat.say(format!("{} HIT STREAK", streak / 50 * 50));
            }
            seat.streak = streak;
            match e {
                Judged::HotStart { .. } => seat.say("HOT START!"),
                Judged::EuphoriaEarned { .. } if !self.setup.mode.banks() => seat.say("EUPHORIA READY"),
                Judged::EuphoriaStarted => seat.say("EUPHORIA!"),
                Judged::StreakLost { streak } if streak >= 25 => seat.say("STREAK LOST"),
                Judged::Freestyle { .. } => cx.audio.tap(None),
                Judged::Rewound { to, .. } => {
                    self.spin = Some(SpinBack::begin(cx, &self.seats[who].chart, to));
                }
                _ => {}
            }
        }
        let clashes: Vec<Clash> = self.battle.drain_clashes().collect();
        for clash in clashes {
            self.clash(cx, clash);
        }
    }

    fn clash(&mut self, cx: &mut Cx, clash: Clash) {
        match clash {
            Clash::RewindReady { who } => self.seats[who].say("REWIND READY"),
            Clash::RewindStolen { who } => {
                self.seats[who].say("REWIND STOLEN");
                self.seats[1 - who].say("REWIND LOST");
                cx.play_sfx(|s| &s.rewind);
            }
            Clash::RewindUsed { who } => {
                self.seats[who].say("REWIND!");
                self.seats[1 - who].say("LOCKED OUT");
            }
            Clash::LockoutOver { .. } | Clash::Taken { .. } | Clash::Over { .. } => {}
            Clash::Checkpoint { index, winner } => {
                let tallies = [0, 1].map(|who| self.battle.tally(who, index).percent());
                let mut share = tallies.map(|p| format!("{p:.0}%"));
                // Equal, but somebody was more precise.
                if let Some(w) = winner.filter(|_| share[0] == share[1]) {
                    share[w].push('+');
                }
                for who in 0..2 {
                    let text = match winner {
                        None => "CHECKPOINT DRAWN",
                        Some(w) if w == who => "CHECKPOINT WON",
                        _ => "CHECKPOINT LOST",
                    };
                    self.seats[who].popup =
                        Some(Popup { text: text.into(), share: Some(share.clone()), t: Timeline::default() });
                }
                if let Some(who) = winner {
                    self.tower.win(who);
                }
                cx.play_sfx(|s| &s.star);
            }
            Clash::Banked { who, streak, by_itself } => {
                self.seats[who].say(format!("{} {streak}", if by_itself { "AUTO-BANKED" } else { "BANKED" }));
                self.tower.win(who);
                cx.play_sfx(|s| &s.star);
            }
            Clash::ExtraBank { who } => self.seats[who].say("EXTRA BANK"),
            Clash::OutOfBanks { who } => self.seats[who].say("OUT OF BANKS"),
            Clash::Knockout { .. } => {
                cx.play_sfx(|s| &s.slam);
                cx.audio.stop(2.6);
            }
        }
    }

    /// One song for two: a stem is out only when nobody keeps it up.
    fn mix(&mut self, cx: &mut Cx) {
        let now = self.view;
        let mut gains = [1.0; 4];
        // Both have the same crossfades, so they are heard as written while both keep to them.
        let mut plans = (0..2).filter(|&w| !self.battle.is_locked(w)).map(|w| self.battle.sides[w].cuts());
        let plan = plans.next().flatten().filter(|first| plans.all(|p| p.as_ref() == Some(first)));
        let mut stems = [false; 4];
        for lane in Lane::ALL {
            let i = lane.index();
            stems[i] = !self.seats.iter().any(|s| s.scratched[i]);
            let playing = (0..2).filter(|&w| !self.battle.is_locked(w) && !self.seats[w].chart.resting(lane, now));
            let on: Vec<bool> = playing
                .map(|w| {
                    let side = &self.battle.sides[w];
                    self.seats[w].scratched[i]
                        || if plan.is_some() { side.lane_kept(lane) } else { side.lane_audible(lane) }
                })
                .collect();
            gains[i] = match on.iter().filter(|on| **on).count() {
                n if n == on.len() => 1.0,
                0 => 0.0,
                _ => HALF,
            };
        }
        let cuts = plan.map(|p| (stems, p));
        if cuts.is_some() && cuts != self.cuts {
            cx.audio.cuts(cuts);
        }
        if gains != self.gains {
            self.gains = gains;
            cx.audio.stem_gains(gains);
        }
        if cuts.is_none() && self.cuts.is_some() {
            cx.audio.cuts(None);
        }
        self.cuts = cuts;
        self.scratch(cx);
        // The dial of whoever turned it first.
        let turned = |w: &usize| self.battle.sides[*w].effect().is_some() && !self.battle.is_locked(*w);
        let zone = self.dial.filter(turned).filter(|&w| self.battle.sides[w].effect_turned());
        let dial = zone
            .or_else(|| (0..2).filter(|w| turned(w)).find(|&w| self.battle.sides[w].effect_turned()))
            .or_else(|| (0..2).find(turned));
        if dial != self.dial {
            (self.dial, self.knob) = (dial, Knob::default());
        }
        self.knob.follow(&mut cx.audio, &self.battle.sides[dial.unwrap_or(0)]);
        // The sampler belongs to whoever has the next freestyle.
        let next = |w: &usize| {
            let free = self.seats[*w].chart.notes.iter().find(|n| n.kind.is_free() && n.end > now);
            free.map_or(f64::MAX, |n| n.start)
        };
        let who = (0..2).min_by(|a, b| next(a).total_cmp(&next(b))).unwrap_or(0);
        self.pads.follow(&mut cx.audio, Some(&self.seats[who].chart), now, |t| t);
    }

    /// Moves the record under the hand of whoever scratches, people first.
    fn scratch(&mut self, cx: &mut Cx) {
        let host = host_time();
        let mut speeds = [None; 3];
        let mut order = [0, 1];
        order.sort_by_key(|&w| !self.setup.players[w].control.human());
        for who in order {
            let session = &self.battle.sides[who];
            let lane = rub::scratching(session).filter(|_| !self.battle.is_locked(who)).map(|n| n.lane.index());
            let seat = &mut self.seats[who];
            if seat.rival.is_some() {
                if let Some(i) = lane {
                    seat.scratched = std::array::from_fn(|k| k == i);
                    speeds[i] = speeds[i].or(Some(rub::pace(session)));
                } else {
                    seat.scratched = [false; 3];
                }
                continue;
            }
            let held = seat.hand.rested(host) < LET_GO;
            for (i, speed) in speeds.iter_mut().enumerate() {
                seat.scratched[i] &= held && lane == Some(i);
                // The first one who has it keeps it.
                if seat.scratched[i] && speed.is_none() {
                    *speed = Some(seat.hand.speed(host) / SCRATCH_SPEED);
                }
            }
        }
        for (i, speed) in speeds.into_iter().enumerate() {
            if speed.is_some() || std::mem::replace(&mut self.driven[i], speed.is_some()) {
                cx.audio.scratch(i, speed);
            }
            self.driven[i] = speed.is_some();
        }
    }

    fn run(&mut self, cx: &mut Cx) {
        let host = host_time();
        let ahead = cx.frame_time.min(0.03) as f64 + cx.settings.video_offset as f64 / 1000.0;
        self.view = self.heard(cx, host + ahead);
        if let Some(spin) = &mut self.spin {
            if !spin.landed(cx, host) {
                return;
            }
            let to = spin.to;
            self.spin = None;
            self.find_faders(cx, to);
        }
        let now = self.heard(cx, host) - GRACE;
        self.judge(now);
        self.react(cx);
        if self.spin.is_none() {
            self.mix(cx);
        }
    }

    fn judge(&mut self, now: f64) {
        for seat in &mut self.seats {
            if seat.rival.as_mut().is_some_and(|r| r.play(&mut self.battle, now)) {
                return;
            }
        }
        self.battle.advance(now);
    }

    /// For captures: advances without audio.
    pub fn skip_to(&mut self, cx: &mut Cx, t: f64) {
        let dt = 1.0 / 120.0;
        self.state = State::Playing;
        self.view = playback_start(&self.seats[0].chart, self.song.on_disc(), LEAD_IN).0;
        // A rewind makes it longer.
        let mut left = (t - self.view) / dt;
        while left > 0.0 && !matches!(self.state, State::Over(_)) {
            left -= 1.0;
            self.view += dt;
            self.judge(self.view);
            self.react(cx);
            if let Some(spin) = self.spin.take() {
                self.view = spin.to;
            }
            self.animate(dt as f32);
            self.look_for_end();
        }
    }

    /// For captures: how it looks some seconds after the end.
    pub fn show_end(&mut self, cx: &mut Cx, seconds: f32) {
        self.skip_to(cx, 2000.0);
        for _ in 0..(seconds * 120.0) as u32 {
            self.view += 1.0 / 120.0;
            self.animate(1.0 / 120.0);
        }
        self.state = State::Over(seconds);
    }

    /// For captures.
    pub fn results(self) -> DuelResults {
        DuelResults::new(self.song, self.setup, self.battle)
    }

    fn look_for_end(&mut self) {
        if self.battle.winner().is_some() && matches!(self.state, State::Playing) {
            self.state = State::Over(0.0);
        }
    }

    fn animate(&mut self, dt: f32) {
        let over = self.battle.winner();
        for (who, seat) in self.seats.iter_mut().enumerate() {
            let session = &self.battle.sides[who];
            let locked = self.battle.is_locked(who);
            let h = &mut seat.highway;
            h.team = Some(Team {
                who,
                leads: self.battle.leads(who),
                locked: locked || over.is_some_and(|w| w == Some(1 - who)),
                earned: self.battle.rewind_progress(who),
            });
            h.spinning_back = self.spin.is_some() && !locked;
            h.arming = seat.rival.as_ref().map_or([false; 3], |r| rub::arming(r.ahead(), session));
            h.ahead_of_play = (self.view - session.time()).clamp(0.0, 0.1);
            h.hand = seat.rival.is_none().then(|| {
                let now = host_time();
                if seat.hand.rested(now) < GLOW_REST { seat.hand.speed(now) / SCRATCH_SPEED } else { 0.0 }
            });
            h.update(dt, session);
            if let Some(p) = &mut seat.popup {
                p.t.tick(dt);
                if p.t.t > 1.9 {
                    seat.popup = None;
                }
            }
        }
        self.tower.update(dt, &self.battle);
    }

    fn leave(&mut self, cx: &mut Cx) -> Go {
        cx.audio.set_paused(false);
        cx.audio.stop(0.2);
        Go::Pop
    }

    fn draw_card(&self, cx: &mut Cx, c: &mut Canvas, grow: f32) {
        let [a, b] = &self.setup.players;
        draw_card(cx, c, &self.song, a.difficulty, None, self.intro, grow);
        let t = self.intro;
        for (who, p) in [a, b].into_iter().enumerate() {
            let k = t.ease(0.45 + 0.25 * who as f32, 0.35, Ease::OutQuint);
            let at = vec2(1400.0 + 40.0 * who as f32, 420.0 + 330.0 * who as f32);
            c.scope(|c| {
                c.fade(k).translate(260.0 * (1.0 - k), 0.0);
                look::raised(c, at, 160.0 * (grow - 1.0), |c| {
                    c.rotate_at(at, -0.05);
                    let (name, size) = theme::shrink(&mut cx.fonts, Face::Poster, &p.name, 110.0, 50.0, 620.0);
                    let w = cx.fonts.width(Face::Poster, &name, size);
                    let color = TEAMS[who];
                    let r = Rect::centered(at, w + 260.0, size * 1.5);
                    look::stroke(c, r.shift(9.0, 12.0), 3.0 + who as f32, 1.0, rgba(0, 0.6), rgba(0, 0.6));
                    look::stroke(c, r, 3.0 + who as f32, 1.0, color, color.scale(0.6));
                    let base = at + vec2(0.0, size * 0.36);
                    look::letters(c, &mut cx.fonts, &name, base, size, Align::Center, Color::WHITE);
                    if let Some(power) = self.setup.power(who) {
                        // On the outside, clear of the VS.
                        let side = if who == 0 { -1.0 } else { 1.0 };
                        draw_power(cx, c, power, at + vec2(0.0, side * (size * 0.75 + 32.0)), 42.0);
                    }
                });
            });
        }
        let k = t.ease(0.95, 0.22, Ease::OutBack);
        let at = vec2(1420.0, 585.0);
        c.scope(|c| {
            c.scale_at(at, 2.0 - k, 2.0 - k).fade(k);
            look::stamp(c, &mut cx.fonts, "VS", at, 74.0, 9.0);
        });
    }

    fn draw_tags(&self, cx: &mut Cx, c: &mut Canvas) {
        for (who, p) in self.setup.players.iter().enumerate() {
            let s = &self.battle.sides[who];
            let below = match self.setup.mode {
                Mode::Stars | Mode::PowerDecks => theme::thousands(s.score()),
                Mode::Checkpoint | Mode::DjBattle => {
                    let tally = self.battle.current().map(|i| self.battle.tally(who, i)).unwrap_or_default();
                    if tally.judged == 0 { "-".into() } else { format!("{:.0}%", tally.percent()) }
                }
                _ => match self.battle.banks(who) {
                    1 => "1 bank".into(),
                    n => format!("{n} banks"),
                },
            };
            let name = cx.fonts.fit(Face::Bold, &p.name, 32.0, 330.0);
            let widths = [cx.fonts.width(Face::Bold, &name, 32.0), cx.fonts.width(Face::Bold, &below, 28.0)];
            // The first player's grows to the right, the second one's to the left.
            let (x, way, align) = if who == 0 { (120.0, 1.0, Align::Left) } else { (1800.0, -1.0, Align::Right) };
            let r = |y: f32, w: f32, h: f32| Rect::new(if who == 0 { x } else { x - w }, y, w, h);
            c.rect(r(292.0, widths[0] + 44.0, 46.0), 0.0, rgb(0x0b0b0c).fade(0.94));
            c.rect(r(338.0, widths[1] + 44.0, 40.0), 0.0, rgb(0x0b0b0c).fade(0.80));
            c.rect(r(292.0, 10.0, 86.0), 0.0, Paint::from(TEAMS[who]).glow(9.0, TEAMS[who].fade(0.6)));
            let at = x + way * 24.0;
            c.text(&mut cx.fonts, Face::Bold, &name, vec2(at, 326.0), 32.0, align, Color::WHITE);
            c.text(&mut cx.fonts, Face::Bold, &below, vec2(at, 368.0), 28.0, align, rgb(0xb8b4ac));
            if let Some(power) = self.setup.power(who) {
                let w = cx.fonts.width(Face::Bold, power_name(power), 24.0);
                c.rect(r(378.0, w + 44.0, 36.0), 0.0, power_color(power).scale(0.85));
                c.text(&mut cx.fonts, Face::Bold, power_name(power), vec2(at, 405.0), 24.0, align, look::INK);
            }
        }
    }

    fn draw_popup(&self, cx: &mut Cx, c: &mut Canvas, who: usize) {
        let Some(p) = &self.seats[who].popup else { return };
        let enter = p.t.ease(0.0, 0.22, Ease::OutBack);
        let leave = p.t.ease(1.55, 0.3, Ease::InCubic);
        // Above the far end of the record, which bends to the right.
        let at = vec2(CENTER[who] + 58.0, 470.0);
        c.scope(|c| {
            c.fade((1.0 - leave) * p.t.ease(0.0, 0.1, Ease::Linear));
            let s = 1.6 - 0.6 * enter + 0.25 * leave;
            c.scale_at(at, s, s);
            let paint = Paint::vertical(rgb(0xf4f2ea), rgb(0xc4c2ba)).shadow(3.0, 5.0, 6.0, rgba(0, 0.9));
            c.text(&mut cx.fonts, Face::Bold, &p.text, at, 44.0, Align::Center, paint);
            let Some([a, b]) = &p.share else { return };
            let y = at.y + 46.0;
            let words = [(a.as_str(), TEAMS[0].mix(Color::WHITE, 0.25)), ("  /  ", Color::WHITE), (b, TEAMS[1])];
            let widths = words.map(|w| cx.fonts.width(Face::Bold, w.0, 38.0));
            let mut x = at.x - widths.iter().sum::<f32>() / 2.0;
            for ((text, color), w) in words.into_iter().zip(widths) {
                let paint = Paint::from(color).shadow(2.0, 4.0, 5.0, rgba(0, 0.9));
                c.text(&mut cx.fonts, Face::Bold, text, vec2(x, y), 38.0, Align::Left, paint);
                x += w;
            }
        });
    }

    fn draw_end(&self, cx: &mut Cx, c: &mut Canvas, since: f32) {
        let Some(winner) = self.battle.winner() else { return };
        let t = Timeline { t: since };
        for who in 0..2 {
            let text = match winner {
                None => "DRAW",
                Some(w) if w == who && self.battle.knockout() => "KNOCKOUT",
                Some(w) if w == who => "MIX WON",
                _ => "MIX LOST",
            };
            let k = t.ease(0.15 + 0.12 * (winner != Some(who)) as u8 as f32, 0.24, Ease::OutQuint);
            let at = vec2(CENTER[who] + 20.0, 640.0);
            look::raised(c, at, 600.0 * (1.0 - k), |c| {
                c.fade(k).rotate_at(at, -0.05);
                let size = if winner == Some(1 - who) { 76.0 } else { 104.0 };
                let w = cx.fonts.width(Face::Poster, text, size);
                let r = Rect::centered(at, w + size * 2.6, size * 1.6);
                look::stroke(c, r, 5.0 + who as f32, 1.0, look::INK.fade(0.97), look::INK.fade(0.90));
                let color = TEAMS[who].mix(Color::WHITE, if winner == Some(who) { 0.35 } else { 0.05 });
                look::letters(c, &mut cx.fonts, text, at + vec2(0.0, size * 0.36), size, Align::Center, color);
            });
        }
    }
}

impl Screen for Duel {
    fn song(&self) -> bool {
        true
    }

    fn raw(&self) -> bool {
        matches!(self.state, State::Playing | State::CountIn(_))
    }

    fn hands(&self, cx: &Cx) -> Hands {
        let plays = |c| self.setup.players.iter().any(|p| p.control == c);
        match self.state {
            State::Playing | State::CountIn(_) if plays(Control::Device(Source::Keyboard)) => Hands::KeysAndMouse,
            State::Playing | State::CountIn(_) if plays(Control::Any) => own_hands(cx),
            _ => Hands::Menu,
        }
    }

    fn input(&mut self, cx: &mut Cx, e: &Event) -> Go {
        let who = (0..2).find(|&w| self.setup.players[w].control.hears(e.source));
        if let Kind::Connected(false) = e.kind {
            if who.is_some_and(|w| self.setup.players[w].control != Control::Any) {
                self.pause(cx, Some("A turntable was unplugged. Reconnect it, then resume."));
            }
            return Go::Stay;
        }
        if let (Kind::Button { button: Button::Start | Button::Back, down: true }, State::Playing) =
            (e.kind, &self.state)
        {
            self.pause(cx, None);
            return Go::Stay;
        }
        let Some(who) = who else { return Go::Stay };
        let releasing = matches!(e.kind, Kind::Button { down: false, .. } | Kind::Fader { .. });
        let paused = matches!(self.state, State::Paused { .. } | State::CountIn(_));
        if !(matches!(self.state, State::Playing) || paused && releasing) {
            return Go::Stay;
        }
        match e.kind {
            Kind::Button { button, down } => match (lane_of(cx, e.source, button), button, down) {
                (Some(l), _, true) => self.act(cx, who, e.time, Action::Down(l)),
                (Some(l), _, false) => self.act(cx, who, e.time, Action::Up(l)),
                (_, Button::Euphoria | Button::Confirm, true) => self.act(cx, who, e.time, Action::Euphoria),
                (_, Button::Rewind, true) => self.act(cx, who, e.time, Action::Rewind),
                _ => {}
            },
            Kind::Platter { raw, .. } => self.platter(cx, who, raw, e.time, e.source != Source::Keyboard),
            Kind::Fader { zone, .. } => self.act(cx, who, e.time, Action::Fader(zone)),
            Kind::Effects(position) => self.act(cx, who, e.time, Action::Dial(position)),
            _ => {}
        }
        self.react(cx);
        Go::Stay
    }

    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        match &mut self.state {
            State::Paused { list, .. } => {
                list.nav(cx, nav);
                match (nav, list.index) {
                    (Nav::Confirm, 0) | (Nav::Back | Nav::Start, _) => {
                        cx.play_sfx(|s| &s.confirm);
                        self.state = State::CountIn(1.8);
                    }
                    (Nav::Confirm, 1) => {
                        cx.play_sfx(|s| &s.confirm);
                        cx.audio.set_paused(false);
                        self.restart(cx);
                    }
                    (Nav::Confirm, 2) => {
                        cx.play_sfx(|s| &s.confirm);
                        return Go::Push(Box::new(SettingsScreen::during_song()));
                    }
                    (Nav::Confirm, _) => return self.leave(cx),
                    _ => {}
                }
            }
            State::Failed(_) | State::Loading(_) if matches!(nav, Nav::Back | Nav::Confirm) => return self.leave(cx),
            _ => {}
        }
        Go::Stay
    }

    fn suspend(&mut self, cx: &mut Cx) {
        self.away = matches!(self.state, State::Loading(_));
        self.pause(cx, None);
    }

    fn resume(&mut self, cx: &mut Cx) {
        for (who, seat) in self.seats.iter_mut().enumerate() {
            seat.highway.speed = self.setup.speed(cx, who);
            seat.highway.flipped = cx.settings.input.flipped;
        }
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.intro.tick(dt);
        match &mut self.state {
            State::Loading(rx) => {
                if self.music.is_none() {
                    match rx.try_recv() {
                        Ok(Ok(m)) => self.music = Some(Arc::new(m)),
                        Ok(Err(e)) => {
                            log::error!("{}: {e:#}", self.song.id);
                            self.state = State::Failed(format!("{e:#}"));
                            return Go::Stay;
                        }
                        Err(_) => {}
                    }
                }
                let street = cx.settings.street;
                if street && self.intro.t > 0.55 {
                    cx.street.needle(true);
                    if self.intro.t > 1.05 && !std::mem::replace(&mut self.landed, true) {
                        cx.play_sfx(|s| &s.needle);
                    }
                }
                if self.music.is_some() && self.intro.t > 2.2 {
                    self.dive = street.then_some(0.0);
                    if street {
                        cx.play_sfx(|s| &s.dive);
                    }
                    self.start(cx, LEAD_IN + if street { DIVE as f64 } else { 0.0 });
                    if std::mem::take(&mut self.away) {
                        self.pause(cx, None);
                    }
                }
            }
            State::Playing => {
                self.dive = self.dive.map(|d| d + dt).filter(|d| *d < DIVE + SURFACE);
                self.run(cx);
                self.look_for_end();
            }
            State::Paused { list, t, .. } => {
                list.tick(dt);
                t.tick(dt);
            }
            State::CountIn(left) => {
                *left -= dt;
                if *left <= 0.0 {
                    cx.audio.set_paused(false);
                    self.state = State::Playing;
                }
            }
            State::Over(since) => {
                *since += dt;
                let done = *since > 3.4;
                self.view = if self.battle.knockout() { self.view + dt as f64 } else { self.heard(cx, host_time()) };
                if done {
                    cx.audio.stop(1.0);
                    if self.setup.players[0].control.human() {
                        cx.finished.push(Finished {
                            song: self.song.id.clone(),
                            difficulty: self.setup.players[0].difficulty,
                            stars: self.battle.sides[0].stats().stars,
                            won: Some(self.battle.winner() == Some(Some(0))),
                        });
                    }
                    let battle =
                        std::mem::replace(&mut self.battle, Self::battle(&self.setup, &self.seats, &self.marks));
                    let results = DuelResults::new(self.song.clone(), self.setup.clone(), battle);
                    return Go::Replace(Box::new(results));
                }
            }
            State::Failed(_) => {}
        }
        if matches!(self.state, State::Playing | State::Over(_)) {
            self.animate(dt);
        }
        Go::Stay
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        match &self.state {
            State::Loading(_) => {
                cx.street.label = theme::difficulty(self.setup.players[0].difficulty);
                look::street(cx, c, Spot::Deck);
                return self.draw_card(cx, c, 1.0);
            }
            State::Failed(why) => return draw_failed(cx, c, why, self.intro),
            _ => {}
        }
        if let (Some(d), State::Playing) = (self.dive, &self.state)
            && d < DIVE
        {
            let k = d / DIVE;
            c.stage = Some(cx.street.dive(k));
            c.scope(|c| {
                c.fade((1.0 - k * 2.4).max(0.0));
                self.draw_card(cx, c, 1.0 + 0.6 * k * k);
            });
            return;
        }
        if cx.settings.backdrop {
            let shade = self.seats.iter().map(|s| s.highway.shade()).fold(0.0, f32::max);
            c.stage = Some(self.night.at(self.view, NIGHT * (1.0 - 0.6 * shade)));
        }
        for (who, seat) in self.seats.iter().enumerate() {
            let session = &self.battle.sides[who];
            // Whoever is locked out waits where they were stopped.
            let now = if self.battle.is_locked(who) { session.time() } else { self.view };
            let from = vec2(if seat.highway.flipped { 1920.0 - 948.0 } else { 948.0 }, 1060.0);
            c.scope(|c| {
                c.translate(CENTER[who] - from.x, 0.0).scale_at(from, SCALE, SCALE);
                seat.highway.draw(c, &mut cx.fonts, session, now, None);
            });
        }
        self.tower.draw(c, &mut cx.fonts, &self.battle);
        self.draw_tags(cx, c);
        if let State::Over(since) = self.state {
            self.draw_end(cx, c, since);
        } else {
            (0..2).for_each(|who| self.draw_popup(cx, c, who));
        }
        if let Some(d) = self.dive {
            draw_surface(c, d);
        }
        match &self.state {
            State::Paused { list, t, why } => {
                let place = (self.view, self.seats[0].chart.end);
                draw_pause(cx, c, list, t, *why, mode_name(self.setup.mode), place);
            }
            State::CountIn(left) => draw_count_in(cx, c, *left),
            _ => {}
        }
    }
}

/// The name of a power deck on a stroke of its color.
pub(super) fn draw_power(cx: &mut Cx, c: &mut Canvas, power: Power, at: Vec2, size: f32) {
    let (name, color) = (power_name(power), power_color(power));
    let w = cx.fonts.width(Face::Poster, name, size);
    let r = Rect::centered(at, w + size * 3.0, size * 1.6);
    look::stroke(c, r.shift(5.0, 7.0), 15.0, 1.0, rgba(0, 0.6), rgba(0, 0.6));
    look::stroke(c, r, 15.0, 1.0, color, color.scale(0.75));
    look::letters(c, &mut cx.fonts, name, at + vec2(0.0, size * 0.36), size, Align::Center, Color::WHITE);
}

pub fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Checkpoint => "Checkpoint battle",
        Mode::DjBattle => "DJ battle",
        Mode::Stars => "Star battle",
        Mode::PowerDecks => "Power deck battle",
        Mode::Streak => "Streak battle",
        Mode::Accumulator => "Accumulator",
    }
}
