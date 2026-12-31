//! Gameplay: feeds inputs to the judge on the audio clock and draws the result.

use super::campaign::nearest;
use super::{List, Results, SettingsScreen};
use crate::app::{Cx, Finished, Go, Loading, Nav, Screen, load_music};
use crate::highway::Highway;
use crate::hud::{Hud, SongTag};
use crate::knob::Knob;
use crate::look::{self, Hang};
use crate::pads::Pads;
use crate::rub::{self, Rub};
use crate::street::{DIVE, NIGHT, Night, Spot};
use crate::theme;
use djc_audio::Music;
use djc_core::{
    Action, Compiled, Difficulty, Event as Judged, Input, Lane, Playback, Power, Recorder, Replay, Rules, Session,
    perfect_run,
};
use djc_input::{Button, Event, Hand, Hands, Kind, Source};
use djc_platform::host_time;
use djc_song::{ScoreEntry, Song};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, rgb, rgba, vec2};
use std::collections::VecDeque;
use std::sync::Arc;

/// Seconds before the first bar, for the lanes to scroll in.
pub(super) const LEAD_IN: f64 = 2.6;
/// Seconds to fade in the highway after the camera dives into the record.
pub(super) const SURFACE: f32 = 0.45;
/// The judge runs this many seconds late, so an input still in the queue does not count as missing.
pub(super) const GRACE: f64 = 0.004;
/// Shortest spin of a rewind in seconds. It lasts up to a beat longer, to land on the beat.
pub(super) const SPIN_BACK: f64 = 0.55;
/// Longest time to wait for it.
pub(super) const SPIN_LIMIT: f64 = 3.0;
/// The platter does not rewind this many seconds before a scratch.
pub(super) const SCRATCH_AHEAD: f64 = 0.3;
/// Seconds before the next song of a set from which on input is also for that one.
const OVERLAP: f64 = 0.5;
/// Seconds after its start until the song before is judged to the end, on top of the time to hit a note.
const HAND_OVER: f64 = 0.05;
/// Seconds in which the end of a song dies away under the next one.
const TAIL: f32 = 2.5;
/// Seconds without movement after which a hand lets go of a scratched lane.
pub(super) const LET_GO: f64 = 0.35;
/// The same for its glow. Longer than the zeros between the readings of a slow turn.
pub(super) const GLOW_REST: f64 = 0.06;
/// Raw platter speed for normal playback of a scratched stem.
pub(super) const SCRATCH_SPEED: f32 = 4.0;
pub(super) const PAUSE_ROWS: [&str; 4] = ["RESUME", "RESTART MIX", "OPTIONS", "QUIT"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Player,
    /// The bot plays. Scores are not kept.
    Demo,
    /// An earlier run is played again. Its score is on the board already.
    Replay,
}

enum State {
    /// Its music is not needed yet, there is another song before it.
    Waiting,
    Loading(Loading),
    Playing,
    Paused {
        list: List,
        t: Timeline,
        why: Option<&'static str>,
    },
    /// Seconds left before playing resumes.
    CountIn(f32),
    /// The music is over, effects still finish. Seconds.
    Done(f32),
    Failed(String),
}

/// A rewind in progress. The clock only turns back once the audio thread has handled the command.
pub(super) struct SpinBack {
    pub to: f64,
    pub turning: bool,
    pub since: f64,
}

impl SpinBack {
    /// Turns the song back, to land on a time of the chart.
    pub fn begin(cx: &mut Cx, chart: &Compiled, to: f64) -> Self {
        let offset = cx.settings.audio_offset as f64 / 1000.0;
        let beat = chart.tempo.seconds_f(chart.tempo.ticks(to) + djc_core::PPQ as f64) - to;
        cx.audio.spin_back(to + offset, SPIN_BACK, beat);
        Self { to, turning: false, since: host_time() }
    }

    /// Whether the song goes forward again.
    pub fn landed(&mut self, cx: &Cx, host: f64) -> bool {
        let rate = cx.audio.clock().rate();
        self.turning |= rate < 0.0;
        (self.turning && rate > 0.0) || host - self.since >= SPIN_LIMIT
    }
}

/// The next song of a set. It is made ready while the one before it plays, and they overlap for a moment.
struct Next {
    play: Box<Play>,
    /// When it starts, in the time of the song before.
    at: f64,
    /// The mixer has it, so it will start in time.
    queued: bool,
    /// It is close enough to be played already.
    open: bool,
}

pub struct Play {
    song: Song,
    difficulty: Difficulty,
    mode: Mode,
    chart: Arc<Compiled>,
    fingerprint: u64,
    session: Session,
    highway: Highway,
    hud: Hud,
    /// The window lost focus while the song was loading.
    away: bool,
    state: State,
    music: Option<Arc<Music>>,
    /// What the bot has yet to do.
    bot: VecDeque<Input>,
    /// Everything the player does goes through here.
    recorder: Recorder,
    playback: Option<Playback>,
    spin: Option<SpinBack>,
    /// The player's hand on the platter.
    hand: Hand,
    /// Last device used, to pause when it is unplugged.
    device: Option<Source>,
    gains: [f32; 4],
    cuts: Option<([bool; 4], djc_core::Cuts)>,
    /// Lanes currently driven by the platter.
    scratched: [bool; 3],
    /// Scratch movement for the bot.
    rub: Rub,
    pads: Pads,
    knob: Knob,
    intro: Timeline,
    /// Seconds since the camera dive started.
    dive: Option<f32>,
    landed: bool,
    view: f64,
    night: Night,
    next: Option<Next>,
    /// Seconds from the start of the clock to the start of this song, while the one before is still on.
    shift: f64,
    power: Option<Power>,
    /// For captures: where to start.
    from: Option<f64>,
}

/// Disc mixes can start with music intended for the previous song's outro.
/// Seek the transport only, keeping chart, input and replay times in song seconds.
pub(super) fn playback_start(chart: &Compiled, on_disc: bool, lead: f64) -> (f64, f32) {
    if on_disc {
        let first = [
            chart.notes.first().map(|n| n.start),
            chart.fader.first().map(|f| f.time),
            chart.spikes.first().map(|s| s.time),
            chart.auto_fader.iter().find(|a| a.2 != djc_core::FaderPos::Center).map(|a| a.0),
            chart.free_fader.first().map(|z| z.0),
            chart.effects.first().map(|e| e.start),
        ]
        .into_iter()
        .flatten()
        .reduce(f64::min);
        if let Some(t) = first {
            let start = (t - 5.0).max(-lead);
            return (start, if start >= 0.0 { 1.0 } else { 0.0 });
        }
    }
    (-lead, 0.0)
}

/// Whether a movement of the platter is meant for a note, even if the player missed it.
pub(super) fn scratch_near(session: &Session) -> bool {
    let (notes, now) = (&session.chart.notes, session.time());
    let from = notes.partition_point(|n| n.start < now - 20.0);
    let near = notes[from..].iter().take_while(|n| n.start <= now + SCRATCH_AHEAD);
    near.into_iter().any(|n| n.kind.scratches() && n.end >= now)
}

/// Keyboard and mouse in a song. Beside a turntable that is being used, the mouse only lies there.
pub(super) fn own_hands(cx: &Cx) -> Hands {
    if cx.controller.is_none() { Hands::KeysAndMouse } else { Hands::Keys }
}

/// The lane that a button plays.
pub(super) fn lane_of(cx: &Cx, source: Source, button: Button) -> Option<Lane> {
    let flipped = cx.settings.input.flipped && source == Source::Keyboard;
    match button {
        // With a flipped deck the left key still plays the left lane, whatever its color.
        Button::Green => Some(if flipped { Lane::Blue } else { Lane::Green }),
        Button::Blue => Some(if flipped { Lane::Green } else { Lane::Blue }),
        Button::Red => Some(Lane::Red),
        _ => None,
    }
}

impl Play {
    /// Fails if the chart cannot be read.
    pub fn new(cx: &mut Cx, song: &Song, difficulty: Difficulty, mode: Mode) -> anyhow::Result<Self> {
        let mut play = Self::waiting(cx, song, difficulty, mode)?;
        play.load(cx);
        Ok(play)
    }

    fn load(&mut self, cx: &mut Cx) {
        cx.audio.brake(0.55);
        self.state = State::Loading(load_music(&self.song, Some(self.difficulty), cx.audio.sample_rate()));
    }

    fn waiting(cx: &Cx, song: &Song, difficulty: Difficulty, mode: Mode) -> anyhow::Result<Self> {
        let (compiled, fingerprint) = song.compiled(difficulty)?;
        let chart = Arc::new(compiled);
        let tracks = song.file.tracks.iter().map(|t| (t.artist.clone(), t.title.clone())).collect();
        let mut highway = Highway::new(chart.clone());
        highway.speed = cx.settings.lane_speed;
        highway.flipped = cx.settings.input.flipped;
        Ok(Self {
            session: Session::new(chart.clone(), Rules::for_difficulty(difficulty)),
            bot: Self::bot(&chart, mode),
            highway,
            hud: {
                let mut hud = Hud::new(SongTag { tracks });
                hud.flipped = cx.settings.input.flipped;
                hud
            },
            away: false,
            state: State::Waiting,
            song: song.clone(),
            night: Night::new(&chart.tempo, chart.end),
            chart,
            fingerprint,
            difficulty,
            mode,
            music: None,
            recorder: Recorder::default(),
            playback: None,
            spin: None,
            hand: Hand::default(),
            device: None,
            gains: [1.0; 4],
            cuts: None,
            scratched: [false; 3],
            rub: Rub::default(),
            pads: Pads::default(),
            knob: Knob::default(),
            intro: Timeline::default(),
            view: -LEAD_IN,
            dive: None,
            landed: false,
            next: None,
            shift: 0.0,
            power: None,
            from: None,
        })
    }

    fn session(&self) -> Session {
        Session::with_power(self.chart.clone(), Rules::for_difficulty(self.difficulty), self.power)
    }

    /// With a power deck.
    pub fn powered(mut self, power: Option<Power>) -> Self {
        self.highway.speed *= power.map_or(1.0, Power::speed);
        self.power = power;
        self.session = self.session();
        self
    }

    /// Goes on with other songs, without a break and without results in between.
    pub fn then(mut self, cx: &Cx, songs: &[Song]) -> Self {
        for (i, song) in songs.iter().enumerate() {
            let next = Self::waiting(cx, song, nearest(song, cx.settings.difficulty), self.mode);
            match next.and_then(|next| Ok((next, self.out()?))) {
                Ok((next, at)) => {
                    let play = Box::new(next.powered(self.power).then(cx, &songs[i + 1..]));
                    self.next = Some(Next { play, at, queued: false, open: false });
                    break;
                }
                Err(e) => log::error!("{}: {e:#}", song.id),
            }
        }
        self
    }

    /// When the next song of a set starts. The same on every difficulty, as the easy charts can end early.
    fn out(&self) -> anyhow::Result<f64> {
        let hardest = self.song.file.charts.keys().max().copied().unwrap_or(self.difficulty);
        Ok(self.song.compiled(hardest)?.0.out().max(self.chart.out()))
    }

    /// Plays a run from the scoreboard again. Fails if it would not come to the same score any more.
    pub fn watch(
        cx: &mut Cx,
        song: &Song,
        difficulty: Difficulty,
        entry: &ScoreEntry,
        replay: Replay,
    ) -> anyhow::Result<Self> {
        let mut play = Self::new(cx, song, difficulty, Mode::Replay)?.powered(entry.power);
        let mut check = play.session();
        replay.run(&mut check);
        if check.score() != entry.score {
            log::warn!("replay comes to {} instead of {}", check.score(), entry.score);
            anyhow::bail!("The song or the scoring has changed since, so this replay no longer fits.");
        }
        play.playback = Some(Playback::new(replay));
        Ok(play)
    }

    fn bot(chart: &Compiled, mode: Mode) -> VecDeque<Input> {
        if mode == Mode::Demo { perfect_run(chart).into() } else { VecDeque::new() }
    }

    fn restart(&mut self, cx: &mut Cx) {
        self.reset(cx);
        self.start(cx, LEAD_IN);
    }

    /// Back to the state before the first note.
    fn reset(&mut self, cx: &Cx) {
        self.session = self.session();
        self.bot = Self::bot(&self.chart, self.mode);
        self.recorder = Recorder::default();
        self.playback.iter_mut().for_each(Playback::restart);
        self.highway = Highway::new(self.chart.clone());
        self.hud = Hud::new(SongTag {
            tracks: self.song.file.tracks.iter().map(|t| (t.artist.clone(), t.title.clone())).collect(),
        });
        self.face(cx);
        (self.spin, self.hand) = (None, Hand::default());
        self.dive = None;
    }

    /// Settings can change during a pause.
    fn face(&mut self, cx: &Cx) {
        self.highway.speed = cx.settings.lane_speed * self.power.map_or(1.0, Power::speed);
        self.highway.flipped = cx.settings.input.flipped;
        self.hud.flipped = cx.settings.input.flipped;
        if let Some(next) = &mut self.next {
            next.play.face(cx);
        }
    }

    fn start(&mut self, cx: &mut Cx, lead: f64) {
        let Some(music) = self.music.clone() else { return };
        if !self.song.on_disc() {
            self.highway.mix_cues(&music, false);
        }
        (self.gains, self.cuts) = ([1.0; 4], None);
        self.knob = Knob::default();
        self.rub = Rub::default();
        self.pads = Pads::default();
        self.scratched = [false; 3];
        for stem in 0..3 {
            cx.audio.scratch(stem, None);
        }
        let (mut at, mut fade) = playback_start(&self.chart, self.song.on_disc(), lead);
        if let Some(from) = self.from {
            self.judge(from);
            self.session.drain_events().for_each(drop);
            (at, fade) = (from, 1.0);
        }
        self.view = at;
        cx.audio.play(music, at, fade);
        cx.audio.stem_gains(self.gains);
        self.state = State::Playing;
        self.find_fader(cx, at);
        if let Some(next) = &mut self.next {
            next.queued = false;
        }
        self.close_next(cx);
        self.load_next(cx);
    }

    /// Decodes the music of the next song in the background.
    fn load_next(&mut self, cx: &Cx) {
        if let Some(Next { play, .. }) = &mut self.next
            && matches!(play.state, State::Waiting)
        {
            play.state = State::Loading(load_music(&play.song, Some(play.difficulty), cx.audio.sample_rate()));
        }
    }

    /// Has the next song follow in time as soon as its music is there. If that comes too late, it gets a loading screen.
    fn queue_next(&mut self, cx: &mut Cx) {
        let Some(next) = self.next.as_mut().filter(|n| !n.queued) else { return };
        if let State::Loading(rx) = &next.play.state
            && next.play.music.is_none()
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(music) => next.play.music = Some(Arc::new(music)),
                Err(e) => {
                    log::error!("{}: {e:#}", next.play.song.id);
                    next.play.state = State::Failed(format!("{e:#}"));
                }
            }
        }
        let Some(music) = next.play.music.clone().filter(|_| self.view < next.at - OVERLAP) else { return };
        if !next.play.song.on_disc() {
            next.play.highway.mix_cues(&music, false);
        }
        log::debug!("{} follows at {:.3}", next.play.song.id, next.at);
        cx.audio.follow_with(music, next.at, TAIL);
        next.play.night = Night::new(&next.play.chart.tempo, next.play.chart.end).after(&self.night, next.at);
        self.highway.join(&next.play.highway, next.at);
        next.queued = true;
    }

    /// Whether the next song will start in time.
    fn followed(&self) -> bool {
        self.next.as_ref().is_some_and(|n| n.queued)
    }

    /// The next song, if it is close enough to be played.
    fn coming(&mut self) -> Option<&mut Next> {
        self.next.as_mut().filter(|n| n.open)
    }

    /// The moment between the songs has not come after all.
    fn close_next(&mut self, cx: &Cx) {
        if let Some(next) = self.coming() {
            next.open = false;
            next.play.reset(cx);
        }
    }

    /// Judges and mixes the next song as well, once it is close.
    fn overlap(&mut self, cx: &mut Cx, now: f64) {
        let Some(mut next) = self.next.take_if(|n| n.queued && now >= n.at - OVERLAP) else { return };
        let (play, now) = (&mut next.play, now - next.at);
        play.shift = next.at;
        if !std::mem::replace(&mut next.open, true) {
            play.state = State::Playing;
            (play.gains, play.cuts) = ([1.0; 4], None);
            play.find_fader(cx, now);
            // Buttons can stay down from one song to the other.
            if play.mode == Mode::Player {
                for lane in Lane::ALL.into_iter().filter(|&l| self.session.held(l)) {
                    play.recorder.input(&mut play.session, Input { time: now, action: Action::Down(lane) });
                }
            }
            play.session.drain_events().for_each(drop);
        }
        play.view = self.view - next.at;
        play.judge(now);
        let events = play.react(cx);
        if now >= 0.0 {
            play.mix(cx);
        }
        self.next = Some(next);
        self.flash(&events);
    }

    /// Shows hits in the next song on the highway of this one.
    fn flash(&mut self, events: &[Judged]) {
        for e in events {
            if let Judged::NoteHit { lane, .. } = *e {
                self.highway.flash(lane);
            }
        }
    }

    /// Becomes the next song. This one is over and gets saved.
    fn hand_over(&mut self, cx: &mut Cx) {
        let Some(next) = self.next.take() else { return };
        let mut old = std::mem::replace(self, *next.play);
        cx.audio.turn_over();
        self.shift = 0.0;
        self.view = old.view - next.at;
        self.device = old.device;
        old.judge(old.chart.end + 1.0);
        old.results(cx).save(cx);
        self.highway.take_over(old.highway);
        self.load_next(cx);
    }

    /// Reports the song as played to the end.
    fn results(&mut self, cx: &mut Cx) -> Results {
        let stats = self.session.stats();
        if self.mode == Mode::Player {
            cx.finished.push(Finished {
                song: self.song.id.clone(),
                difficulty: self.difficulty,
                stars: stats.stars,
                won: None,
            });
        }
        Results::new(self.song.clone(), self.difficulty, self.fingerprint, stats, self.mode)
            .with_replay(std::mem::take(&mut self.recorder).finish())
            .powered(self.power)
    }

    /// The crossfader may have been moved while no input was processed.
    fn find_fader(&mut self, cx: &Cx, time: f64) {
        if self.mode == Mode::Player {
            self.recorder.input(&mut self.session, Input { time, action: Action::Fader(cx.fader) });
        }
    }

    /// Song time heard at a host time.
    fn heard(&self, cx: &Cx, host: f64) -> f64 {
        cx.audio.clock().at(host) - cx.settings.audio_offset as f64 / 1000.0 - self.shift
    }

    fn pause(&mut self, cx: &mut Cx, why: Option<&'static str>) {
        if matches!(self.state, State::Playing | State::CountIn(_)) {
            cx.audio.set_paused(true);
            // The platter is not read during a pause.
            let time = self.session.time();
            self.recorder.rest(&mut self.session, time);
            if let Some(Next { play, .. }) = self.coming() {
                let time = play.session.time();
                play.recorder.rest(&mut play.session, time);
            }
            self.state = State::Paused { list: List::new(PAUSE_ROWS.len()), t: Timeline::default(), why };
        }
    }

    /// The lane of the scratch note being played.
    fn scratching(&self) -> Option<Lane> {
        rub::scratching(&self.session).map(|n| n.lane)
    }

    /// `deck`: it is a real platter, which can be thrown back. A mouse has to be pulled back all the time.
    fn platter(&mut self, cx: &mut Cx, raw: i32, time: f64, deck: bool) {
        let turned = self.hand.read(raw, time);
        // During a rewind the record is not in the player's hand.
        if self.mode != Mode::Player || self.spin.is_some() {
            self.hand.scratched();
            return;
        }
        if turned != 0 || raw == 0 {
            self.act(cx, time, Action::Motion(turned));
        } else {
            let time = self.heard(cx, time);
            self.recorder.rest(&mut self.session, time);
        }
        if let Some(lane) = self.scratching() {
            self.scratched[lane.index()] |= turned != 0;
            if turned != 0 {
                self.highway.platter(&self.session);
            }
        }
        if !deck || scratch_near(&self.session) || self.session.rewinds() == 0 {
            self.hand.scratched();
        } else if self.hand.threw_back() {
            self.act(cx, time, Action::Rewind);
        }
    }

    /// Moves the record under the player's hand, or lets go of it.
    fn rub(&mut self, cx: &mut Cx) {
        let now = host_time();
        let lane = self.scratching().filter(|_| self.spin.is_none()).map(Lane::index);
        let held = self.hand.rested(now) < LET_GO;
        for stem in 0..3 {
            if !self.scratched[stem] {
                continue;
            }
            let on = held && lane == Some(stem);
            self.scratched[stem] = on;
            cx.audio.scratch(stem, on.then(|| self.hand.speed(now) / SCRATCH_SPEED));
        }
    }

    fn act(&mut self, cx: &Cx, host: f64, action: Action) {
        if self.mode == Mode::Player && self.spin.is_none() {
            let time = self.heard(cx, host);
            self.recorder.input(&mut self.session, Input { time, action });
        }
    }

    /// An action of the player, for this song or the next one. Where they overlap, a press belongs to the one with
    /// something to hit, and everything else to both.
    fn send(&mut self, cx: &Cx, host: f64, action: Action) {
        let time = self.heard(cx, host);
        let Some(at) = self.coming().map(|n| n.at) else { return self.act(cx, host, action) };
        let after = time >= at;
        let (mine, theirs) = match action {
            Action::Down(lane) => {
                let mine = self.session.expects(lane, time);
                let theirs = self.coming().is_some_and(|n| n.play.session.expects(lane, time - at));
                if mine || theirs { (mine, theirs) } else { (!after, after) }
            }
            Action::Euphoria => (!after, after),
            // It would take the record back from under the next song.
            Action::Rewind => (false, false),
            _ => (true, true),
        };
        if mine {
            self.act(cx, host, action);
        }
        if let Some(next) = self.coming().filter(|_| theirs) {
            next.play.act(cx, host, action);
        }
    }

    fn react(&mut self, cx: &mut Cx) -> Vec<Judged> {
        let events: Vec<Judged> = self.session.drain_events().collect();
        for e in &events {
            self.highway.event(e);
            self.hud.event(e);
            cx.play_event(e);
            match *e {
                Judged::Freestyle { .. } if self.mode != Mode::Demo => cx.audio.tap(None),
                Judged::Rewound { to, .. } => {
                    self.spin = Some(SpinBack::begin(cx, &self.chart, to));
                    self.bot = Self::bot(&self.chart, self.mode);
                    self.bot.retain(|i| i.time >= to);
                    self.close_next(cx);
                }
                Judged::Finished if !self.followed() => self.state = State::Done(1.8),
                _ => {}
            }
        }
        events
    }

    /// Mutes missed and faded lanes and sets up the dial effect.
    fn mix(&mut self, cx: &mut Cx) {
        let mut gains = [1.0; 4];
        // Known in advance, so that the mixer makes them to the sample and not when the next frame gets to it.
        let cuts = self.session.cuts();
        let mut stems = [false; 4];
        for lane in Lane::ALL {
            // A scratch is heard even while its lane is out of the mix.
            let (i, scratched) = (lane.index(), self.scratched[lane.index()]);
            let on = if cuts.is_some() { self.session.lane_kept(lane) } else { self.session.lane_audible(lane) };
            gains[i] = if on || scratched { 1.0 } else { 0.0 };
            stems[i] = !scratched;
        }
        let cuts = cuts.map(|c| (stems, c));
        // Before the gains when they begin and after them when they end, so that nothing slips through.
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
        self.knob.follow(&mut cx.audio, &self.session);
        match self.mode {
            Mode::Demo | Mode::Replay => self.rub.follow(&mut cx.audio, Some(&self.session)),
            Mode::Player => self.rub(cx),
        }
        let now = self.session.time();
        match self.mode {
            Mode::Demo => self.pads.play(&mut cx.audio, &self.chart, now, |t| t),
            _ => self.pads.follow(&mut cx.audio, Some(&self.chart), now, |t| t),
        }
    }

    fn run(&mut self, cx: &mut Cx) {
        let host = host_time();
        let ahead = cx.frame_time.min(0.03) as f64 + cx.settings.video_offset as f64 / 1000.0;
        // What is heard when this frame reaches the screen.
        self.view = self.heard(cx, host + ahead);
        if let Some(spin) = &mut self.spin {
            if !spin.landed(cx, host) {
                return;
            }
            log::debug!("rewound to {:.3}", spin.to);
            self.spin = None;
            self.find_fader(cx, self.session.time());
        }
        let now = self.heard(cx, host) - GRACE;
        let rewound = self.judge(now);
        self.react(cx);
        // From the start of the next song on the lanes and the dial are for that one.
        let over = self.next.as_ref().is_some_and(|n| n.queued && now >= n.at - 0.03);
        if !rewound {
            if !over {
                self.mix(cx);
            }
            self.overlap(cx, now);
        }
        let window = self.session.rules.tap_window + HAND_OVER;
        if self.next.as_ref().is_some_and(|n| n.open && now >= n.at + window) {
            self.hand_over(cx);
        }
        self.queue_next(cx);
    }

    /// Judges everything up to a time. Stops at a rewind of the bot or the replay, and returns whether there was one.
    fn judge(&mut self, now: f64) -> bool {
        if let Some(playback) = &mut self.playback {
            return playback.advance(&mut self.session, now);
        }
        if self.mode == Mode::Player {
            self.recorder.advance(&mut self.session, now);
            return false;
        }
        while let Some(&i) = self.bot.front().filter(|i| i.time <= now) {
            self.bot.pop_front();
            self.session.input(i);
            if i.action == Action::Rewind {
                return true;
            }
        }
        self.session.advance(now);
        false
    }

    /// For captures: starts this many seconds before the next song of the set.
    pub fn near_the_end(mut self, seconds: f64) -> Self {
        self.from = self.next.as_ref().map(|n| n.at - seconds);
        self
    }

    /// For captures: leaves out all input between two times.
    pub fn slip(&mut self, from: f64, to: f64) {
        self.bot.retain(|i| !(from..to).contains(&i.time));
    }

    /// For captures: one more input.
    pub fn press(&mut self, time: f64, action: Action) {
        self.bot.insert(self.bot.partition_point(|i| i.time <= time), Input { time, action });
    }

    /// For captures: how it looks while the record spins back.
    pub fn show_rewind(&mut self) {
        self.highway.spinning_back = true;
        self.hud.message("REWIND!", false);
        for _ in 0..30 {
            self.highway.update(0.01, &self.session);
            self.hud.update(0.01, &self.session);
        }
    }

    /// For captures: advances without audio.
    pub fn skip_to(&mut self, cx: &mut Cx, t: f64) {
        let dt = 1.0 / 120.0;
        self.state = State::Playing;
        while self.view < t {
            self.view += dt;
            self.intro.tick(dt as f32);
            self.judge(self.view);
            self.react(cx);
            self.highway.arming = rub::arming(self.bot.iter(), &self.session);
            self.highway.update(dt as f32, &self.session);
            self.hud.update(dt as f32, &self.session);
        }
    }

    /// For captures.
    pub fn show_pause(&mut self) {
        self.state = State::Paused { list: List::new(PAUSE_ROWS.len()), t: Timeline { t: 2.0 }, why: None };
    }

    fn leave(&mut self, cx: &mut Cx) -> Go {
        cx.audio.set_paused(false);
        cx.audio.stop(0.2);
        Go::Pop
    }

    fn draw_loading(&self, cx: &mut Cx, c: &mut Canvas) {
        cx.street.label = theme::difficulty(self.difficulty);
        look::street(cx, c, Spot::Deck);
        draw_card(cx, c, &self.song, self.difficulty, self.power, self.intro, 1.0);
    }
}

/// The sleeve and names of a song, while it loads. `grow` brings it closer.
pub(super) fn draw_card(
    cx: &mut Cx,
    c: &mut Canvas,
    song: &Song,
    difficulty: Difficulty,
    power: Option<Power>,
    t: Timeline,
    grow: f32,
) {
    let accent = theme::difficulty(difficulty);
    let middle = vec2(520.0, 560.0);
    let how = Hang { near: 500.0 * (grow - 1.0), ..Hang::new(0.20, t.ease(0.0, 0.6, Ease::OutQuint)) };
    look::hang(cx, c, middle, how, |cx, c| {
        let r = Rect::new(190.0, 190.0, 480.0, 480.0);
        c.scope(|c| {
            c.rotate_at(r.center(), -0.045);
            look::sleeve(c, r, Some(&song.id), t.ease(0.25, 0.6, Ease::OutBack), cx.clock * 3.49, accent);
        });
        const ROOM: f32 = 820.0;
        let (title, size) =
            theme::shrink(&mut cx.fonts, Face::Poster, &song.file.title().to_uppercase(), 96.0, 40.0, ROOM);
        let w = cx.fonts.width(Face::Poster, &title, size);
        look::raised(c, vec2(170.0, 800.0), 60.0, |c| {
            let k = t.ease(0.2, 0.35, Ease::OutCubic);
            look::stroke(
                c,
                Rect::new(90.0, 806.0 - size * 1.1, w + 190.0, size * 1.45),
                4.0,
                k,
                look::INK.fade(0.94),
                look::INK.fade(0.88),
            );
            c.scope(|c| {
                c.fade(t.ease(0.35, 0.25, Ease::OutCubic));
                look::letters(c, &mut cx.fonts, &title, vec2(160.0, 800.0), size, Align::Left, Color::WHITE);
            });
            let (artist, size) = theme::shrink(&mut cx.fonts, Face::Regular, &song.file.artist(), 36.0, 24.0, ROOM);
            let w = cx.fonts.width(Face::Regular, &artist, size);
            look::stroke(
                c,
                Rect::new(100.0, 826.0, w + 150.0, 66.0),
                12.0,
                t.ease(0.32, 0.3, Ease::OutCubic),
                look::INK.fade(0.90),
                look::INK.fade(0.82),
            );
            c.scope(|c| {
                c.fade(t.ease(0.45, 0.25, Ease::OutCubic));
                c.text(&mut cx.fonts, Face::Regular, &artist, vec2(160.0, 871.0), size, Align::Left, look::PAPER);
            });
            let name = difficulty.name().to_uppercase();
            let w = cx.fonts.width(Face::Poster, &name, 46.0);
            look::stroke(
                c,
                Rect::new(108.0, 906.0, w + 118.0, 74.0),
                21.0,
                t.ease(0.42, 0.3, Ease::OutCubic),
                accent,
                accent.scale(0.7),
            );
            c.fade(t.ease(0.55, 0.2, Ease::OutCubic));
            look::letters(c, &mut cx.fonts, &name, vec2(160.0, 961.0), 46.0, Align::Left, Color::WHITE);
            if let Some(power) = power {
                let at = 108.0 + w + 150.0 + cx.fonts.width(Face::Poster, super::decks::power_name(power), 40.0) / 2.0;
                super::duel::draw_power(cx, c, power, vec2(at + 30.0, 944.0), 40.0);
            }
        });
    });
}

/// `place` says how far the song is, and `level` how hard it is.
pub(super) fn draw_pause(
    cx: &mut Cx,
    c: &mut Canvas,
    list: &List,
    t: &Timeline,
    why: Option<&str>,
    level: &str,
    place: (f64, f64),
) {
    const PITCH: f32 = 104.0;
    let lines = why.map_or(vec![], |why| cx.fonts.wrap(Face::Regular, why, 28.0, 560.0));
    let r = Rect::new(630.0, 262.0, 660.0, 96.0 + PITCH * PAUSE_ROWS.len() as f32 + 76.0 + 36.0 * lines.len() as f32);
    look::hang(cx, c, r.center(), Hang::new(0.09, t.ease(0.0, 0.40, Ease::OutQuint)), |cx, c| {
        look::slab(c, r, look::PINK, 2.0);
        let row = Rect::new(r.x + 24.0, r.y + 76.0, r.w - 48.0, PITCH);
        look::rows(
            c,
            cx,
            list,
            row,
            PAUSE_ROWS.len(),
            |_| true,
            |c, cx, i, r, near| {
                let k = t.stagger(i, 0.08, 0.04, 0.3, Ease::OutQuint);
                c.fade(k).translate(-60.0 * (1.0 - k), 0.0);
                let size = 64.0 + 8.0 * near;
                look::letters(
                    c,
                    &mut cx.fonts,
                    PAUSE_ROWS[i],
                    vec2(r.x + 30.0, r.center().y + size * 0.37),
                    size,
                    Align::Left,
                    look::PAPER.scale(0.72).mix(Color::WHITE, near),
                );
            },
        );
        let low = row.y + PITCH * PAUSE_ROWS.len() as f32 + 48.0;
        c.text(&mut cx.fonts, Face::Bold, level, vec2(r.x + 54.0, low), 28.0, Align::Left, look::PAPER);
        let place = format!("{} / {}", theme::clock(place.0), theme::clock(place.1));
        c.text(&mut cx.fonts, Face::Regular, &place, vec2(r.right() - 54.0, low), 28.0, Align::Right, look::PAPER);
        for (i, line) in lines.iter().enumerate() {
            c.text(
                &mut cx.fonts,
                Face::Regular,
                line,
                vec2(r.x + 54.0, low + 44.0 + 36.0 * i as f32),
                28.0,
                Align::Left,
                look::ACID,
            );
        }
        look::banner(
            c,
            &mut cx.fonts,
            "PAUSED",
            vec2(r.x + 34.0, r.y + 30.0),
            t.ease(0.12, 0.28, Ease::OutCubic),
            look::PINK,
        );
    });
    look::hints(cx, c, &[("CONTINUE", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc")]);
}

/// The number shown before a paused song goes on.
pub(super) fn draw_count_in(cx: &mut Cx, c: &mut Canvas, left: f32) {
    let n = (left / 0.6).ceil().max(1.0);
    let k = 1.0 - (left / 0.6).fract();
    c.scope(|c| {
        let s = 1.0 + 0.5 * (1.0 - Ease::OutBack.at(k * 2.5));
        c.scale_at(vec2(960.0, 640.0), s, s).fade((1.0 - k) * 2.0);
        c.text(
            &mut cx.fonts,
            Face::Bold,
            &format!("{n:.0}"),
            vec2(960.0, 700.0),
            190.0,
            Align::Center,
            Paint::from(rgb(0xf0eee6)).shadow(4.0, 8.0, 14.0, rgba(0, 0.9)),
        );
    });
}

/// Why a song cannot be played.
pub(super) fn draw_failed(cx: &mut Cx, c: &mut Canvas, why: &str, t: Timeline) {
    let lines = cx.fonts.wrap(Face::Regular, why, 32.0, 1000.0);
    let r = Rect::new(400.0, 440.0, 1120.0, 170.0 + 42.0 * lines.len() as f32);
    look::street(cx, c, Spot::Songs);
    look::hang(cx, c, r.center(), Hang::new(0.10, t.ease(0.0, 0.5, Ease::OutQuint)), |cx, c| {
        let red = theme::RED.scale(0.8);
        look::slab(c, r, red, 5.0);
        for (i, line) in lines.iter().enumerate() {
            c.text(
                &mut cx.fonts,
                Face::Regular,
                line,
                vec2(r.x + 50.0, r.y + 116.0 + 42.0 * i as f32),
                32.0,
                Align::Left,
                theme::TEXT,
            );
        }
        look::banner(
            c,
            &mut cx.fonts,
            "THIS SONG CANNOT BE PLAYED",
            vec2(r.x + 34.0, r.y + 30.0),
            t.ease(0.15, 0.32, Ease::OutCubic),
            red,
        );
    });
    look::hints(cx, c, &[("BACK", theme::RED, "Esc")]);
}

/// Fades in from the dark groove while its walls still rush past. `d` is seconds since the camera dived.
pub(super) fn draw_surface(c: &mut Canvas, d: f32) {
    if d < DIVE {
        return;
    }
    let k = ((d - DIVE) / SURFACE).clamp(0.0, 1.0);
    c.rect(c.bounds(), 0.0, rgba(0, (1.0 - k) * (1.0 - k)));
    for i in 0..5 {
        let out = (k * 1.5 + i as f32 * 0.17).fract();
        let r = 120.0 + 1500.0 * out * out;
        c.arc(
            vec2(960.0, 520.0),
            r,
            3.0 + 26.0 * out,
            0.0,
            1.0,
            Paint::from(rgba(0xffd8b0, 0.16 * (1.0 - k) * out)).additive(),
        );
    }
}

impl Screen for Play {
    fn song(&self) -> bool {
        true
    }

    fn raw(&self) -> bool {
        matches!(self.state, State::Playing | State::CountIn(_))
    }

    fn hands(&self, cx: &Cx) -> Hands {
        match self.state {
            State::Playing | State::CountIn(_) if self.mode == Mode::Player => own_hands(cx),
            _ => Hands::Menu,
        }
    }

    fn input(&mut self, cx: &mut Cx, e: &Event) -> Go {
        if let Kind::Connected(false) = e.kind {
            if self.device == Some(e.source) {
                self.pause(cx, Some("The turntable was unplugged. Reconnect it, then resume."));
            }
            return Go::Stay;
        }
        // During loading the clock still belongs to the preview, even after decoding
        // finishes. Only a paused run should keep processing releases and fader input.
        let releasing = matches!(e.kind, Kind::Button { down: false, .. } | Kind::Fader { .. });
        let paused = matches!(self.state, State::Paused { .. } | State::CountIn(_));
        if !(matches!(self.state, State::Playing) || paused && releasing) {
            return Go::Stay;
        }
        match e.kind {
            Kind::Button { button, down } => {
                self.device = Some(e.source);
                match (lane_of(cx, e.source, button), button, down) {
                    (Some(l), _, true) => self.send(cx, e.time, Action::Down(l)),
                    (Some(l), _, false) => self.send(cx, e.time, Action::Up(l)),
                    (_, Button::Euphoria | Button::Confirm, true) => self.send(cx, e.time, Action::Euphoria),
                    (_, Button::Rewind, true) => self.send(cx, e.time, Action::Rewind),
                    (_, Button::Start | Button::Back, true) => self.pause(cx, None),
                    _ => {}
                }
            }
            Kind::Platter { raw, .. } => {
                let coming = self.coming().is_some();
                self.platter(cx, raw, e.time, e.source != Source::Keyboard && !coming);
                if let Some(next) = self.coming() {
                    next.play.platter(cx, raw, e.time, false);
                }
            }
            Kind::Fader { zone, .. } => self.send(cx, e.time, Action::Fader(zone)),
            Kind::Effects(position) => self.send(cx, e.time, Action::Dial(position)),
            _ => {}
        }
        self.react(cx);
        if let Some(next) = self.coming() {
            let events = next.play.react(cx);
            self.flash(&events);
        }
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
        self.face(cx);
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.intro.tick(dt);
        let mut done = false;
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
                // Leave enough time to read the title.
                if self.music.is_some() && self.intro.t > if street { 1.9 } else { 1.4 } {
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
            State::Done(left) => {
                *left -= dt;
                done = *left <= 0.0;
                self.view = self.heard(cx, host_time());
            }
            State::Waiting | State::Failed(_) => {}
        }
        if !matches!(self.state, State::Paused { .. } | State::CountIn(_) | State::Loading(_)) {
            self.highway.spinning_back = self.spin.is_some();
            self.highway.arming = rub::arming(self.bot.iter(), &self.session);
            self.highway.ahead_of_play = (self.view - self.session.time()).clamp(0.0, 0.1);
            self.highway.hand = (self.mode == Mode::Player).then(|| {
                let now = host_time();
                // Jitter of a deck at rest is no movement.
                if self.hand.rested(now) < GLOW_REST { self.hand.speed(now) / SCRATCH_SPEED } else { 0.0 }
            });
            self.highway.update(dt, &self.session);
            self.hud.update(dt, &self.session);
            if let Some(Next { play, .. }) = self.coming() {
                play.highway.update(dt, &play.session);
                play.hud.update(dt, &play.session);
            }
        }
        if done {
            cx.audio.stop(1.2);
            if self.mode == Mode::Replay {
                return Go::Pop;
            }
            let mut results = self.results(cx);
            // Its music was not there in time.
            if let Some(Next { mut play, .. }) = self.next.take() {
                results.save(cx);
                match play.state {
                    State::Loading(_) | State::Failed(_) => cx.audio.brake(0.55),
                    _ => play.load(cx),
                }
                return Go::Replace(play);
            }
            return Go::Replace(Box::new(results));
        }
        Go::Stay
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        match &self.state {
            State::Loading(_) => return self.draw_loading(cx, c),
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
                draw_card(cx, c, &self.song, self.difficulty, self.power, self.intro, 1.0 + 0.6 * k * k);
            });
            return;
        }
        let next = self.next.as_ref().filter(|n| n.queued).map(|n| (&n.play, self.view - n.at));
        if cx.settings.backdrop {
            let light = NIGHT * (1.0 - 0.6 * self.highway.shade());
            c.stage = Some(match next {
                Some((play, now)) if now >= 0.0 => play.night.at(now, light),
                _ => self.night.at(self.view, light),
            });
        }
        let ahead = next.map(|(play, now)| (&play.highway, &play.session, now));
        self.highway.draw(c, &mut cx.fonts, &self.session, self.view, ahead);
        self.hud.draw(c, &mut cx.fonts, matches!(self.state, State::Paused { .. }));
        match self.mode {
            Mode::Player => {}
            Mode::Demo => _ = theme::tag(c, &mut cx.fonts, "DEMO", vec2(1660.0, 1110.0), 34.0),
            Mode::Replay => _ = theme::tag(c, &mut cx.fonts, "REPLAY", vec2(1640.0, 1110.0), 34.0),
        }
        if let Some(d) = self.dive {
            draw_surface(c, d);
        }
        match &self.state {
            State::Paused { list, t, why } => {
                let place = (self.view, self.chart.end);
                draw_pause(cx, c, list, t, *why, self.difficulty.name(), place);
            }
            State::CountIn(left) => draw_count_in(cx, c, *left),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::{Chart, Note, NoteKind, PPQ, Phase, ScratchDir, TempoMap};

    #[test]
    fn disc_intro_leaves_five_seconds_before_the_first_playable_cue() {
        let tempo = TempoMap::constant(120.0, 0.0);
        let note = Note { tick: 135 * PPQ, lane: Lane::Blue, kind: NoteKind::Tap };
        let mut chart = Chart { notes: vec![note], ..Default::default() };
        let start = |chart: &Chart, disc| playback_start(&chart.compile(&tempo).unwrap(), disc, LEAD_IN);
        assert_eq!(start(&chart, true), (62.5, 1.0));
        assert_eq!(start(&chart, false), (-LEAD_IN, 0.0));
        chart.fader.push(djc_core::FaderChange { tick: 15 * PPQ, pos: djc_core::FaderPos::Left });
        assert_eq!(start(&chart, true), (2.5, 1.0));
        chart.fader.clear();
        let span = djc_core::Span { tick: 15 * PPQ, len: PPQ };
        chart.auto_fader.push(djc_core::AutoFade { span, pos: djc_core::FaderPos::Left });
        assert_eq!(start(&chart, true), (2.5, 1.0), "the same on every difficulty");
        chart.auto_fader.clear();
        chart.notes[0].tick = 8 * PPQ;
        assert_eq!(start(&chart, true), (-1.0, 0.0));
        chart.notes[0].tick = 0;
        assert_eq!(start(&chart, true), (-LEAD_IN, 0.0));
        assert_eq!(start(&Chart::default(), true), (-LEAD_IN, 0.0));
    }

    /// A performance on the real deck, in real time.
    struct Rig {
        cx: Cx,
        play: Play,
        /// Readings of the platter, 10 ms apart.
        platter: Vec<i32>,
        next: f64,
    }

    impl Rig {
        fn send(&mut self, kind: Kind) {
            self.play.input(&mut self.cx, &Event { time: host_time(), source: Source::Pad(0), kind });
        }
        fn button(&mut self, button: Button, down: bool) {
            self.send(Kind::Button { button, down });
        }
        /// Runs until a song time, or while a condition holds.
        fn run(&mut self, on: impl Fn(&Play) -> bool) {
            let limit = host_time() + 10.0;
            while on(&self.play) {
                assert!(host_time() < limit, "stuck at {:.2}", self.play.view);
                std::thread::sleep(std::time::Duration::from_millis(3));
                if host_time() >= self.next && !self.platter.is_empty() {
                    self.next = host_time() + 0.010;
                    let raw = self.platter.remove(0);
                    self.send(Kind::Platter { raw, dt: 0.0 });
                }
                self.cx.audio.update();
                self.play.update(&mut self.cx, 0.003);
            }
        }
        fn until(&mut self, t: f64) {
            self.run(|p| p.session.time() < t);
        }
    }

    #[test]
    fn loading_inputs_cannot_judge_notes_on_the_preview_clock() {
        let root = std::env::temp_dir().join(format!("djclone-preview-{}", std::process::id()));
        let song = crate::capture::sampler_song(&root.join("songs")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let music = Arc::new(Music::default());
        cx.audio.play(music.clone(), 45.0, 0.0);
        let mut play = Play::new(&mut cx, &song, Difficulty::Hard, Mode::Player).unwrap();
        play.music = Some(music);
        let mut rig = Rig { cx, play, platter: vec![], next: 0.0 };
        rig.button(Button::Green, false);
        rig.send(Kind::Fader { zone: djc_core::FaderPos::Center, position: 0.0, delta: 0.0 });
        assert!(rig.play.session.time() <= 0.0);
        rig.play.start(&mut rig.cx, 0.0);
        rig.button(Button::Green, true);
        assert_eq!(rig.play.session.note(0).phase, Phase::Hit);
        assert!(rig.play.session.score() > 0);
    }

    #[test]
    fn songs_of_a_set_overlap() {
        let root = std::env::temp_dir().join(format!("djclone-chain-{}", std::process::id()));
        let song = crate::capture::sampler_song(&root.join("songs")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        cx.settings.difficulty = Difficulty::Hard;
        // 120 BPM. The first song ends with a tap at 2 s, on which the second begins with another.
        let red = [2, 4].map(|b| Note { tick: b * PPQ, lane: Lane::Red, kind: NoteKind::Tap });
        let green = [0, 4].map(|b| Note { tick: b * PPQ, lane: Lane::Green, kind: NoteKind::Tap });
        let chart = |notes: &[Note]| {
            let chart = Chart { notes: notes.to_vec(), ..Default::default() };
            Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap())
        };
        let mut second = song.clone();
        second.id = "second".into();
        let mut play = Play::new(&mut cx, &song, Difficulty::Hard, Mode::Player).unwrap().then(&cx, &[second]);
        play.chart = chart(&red);
        play.music = Some(Arc::new(Music::default()));
        play.reset(&cx);
        let next = play.next.as_mut().unwrap();
        next.at = play.chart.out();
        assert_eq!(next.at, 2.0);
        next.play.chart = chart(&green);
        next.play.reset(&cx);
        play.start(&mut cx, 0.3);
        let mut r = Rig { cx, play, platter: vec![], next: 0.0 };
        let view = |r: &mut Rig, t: f64| r.run(|p| p.view < t);
        let tap = |r: &mut Rig, button| [true, false].map(|down| r.button(button, down));
        view(&mut r, 1.0);
        tap(&mut r, Button::Red);
        assert!(r.play.followed() && r.play.coming().is_none());
        // Started over shortly before the end, everything is as it was.
        view(&mut r, 1.7);
        assert!(r.play.coming().is_some());
        r.play.restart(&mut r.cx);
        assert!(r.play.coming().is_none() && r.play.session.score() == 0);
        r.play.from = Some(0.8);
        r.play.restart(&mut r.cx);
        view(&mut r, 1.0);
        tap(&mut r, Button::Red);
        // Both can be hit at once, and a pause does no harm.
        view(&mut r, 1.96);
        tap(&mut r, Button::Green);
        tap(&mut r, Button::Red);
        assert_eq!((r.play.session.streak(), r.play.coming().unwrap().play.session.streak()), (2, 1));
        r.play.pause(&mut r.cx, None);
        std::thread::sleep(std::time::Duration::from_millis(60));
        r.play.state = State::Playing;
        r.cx.audio.set_paused(false);
        r.run(|p| p.song.id != "second");
        assert!((0.1..0.4).contains(&r.play.view), "{}", r.play.view);
        assert_eq!(r.cx.finished.len(), 1);
        assert_eq!((r.cx.finished[0].song.as_str(), r.cx.finished[0].stars), (song.id.as_str(), 5));
        // From here on it is a song like any other.
        view(&mut r, 1.0);
        tap(&mut r, Button::Blue);
        assert_eq!(r.play.session.streak(), 0);
        view(&mut r, 2.0);
        tap(&mut r, Button::Green);
        assert_eq!(r.play.session.stats().notes_hit, 2);
        assert!((r.cx.audio.clock().rate() - 1.0).abs() < 1e-6);
        assert!(r.play.next.is_none());
        r.run(|p| !matches!(p.state, State::Done(_)));
        drop(r);
        _ = std::fs::remove_dir_all(root);
    }

    /// Bots through the joints of real sets, in real time: `DJC_DISCS=<folder> cargo test -- --ignored real_sets`
    #[test]
    #[ignore]
    fn real_sets_go_on_without_a_break() {
        let discs = std::path::PathBuf::from(std::env::var("DJC_DISCS").unwrap());
        let mut library = djc_song::Library::default();
        library.discs(&discs).unwrap();
        let sets = library.campaigns.iter().flat_map(|c| c.sets().map(|s| s.1.mixes.clone()).collect::<Vec<_>>());
        let pairs: Vec<[Song; 2]> = sets
            .flat_map(|m| m.windows(2).map(|w| [w[0].clone(), w[1].clone()]).collect::<Vec<_>>())
            .step_by(9)
            .map(|p| p.each_ref().map(|id| library.songs.iter().find(|s| s.id == *id).cloned()))
            .filter_map(|[a, b]| Some([a?, b?]))
            .collect();
        assert!(!pairs.is_empty());
        std::thread::scope(|s| {
            for (i, [a, b]) in pairs.iter().enumerate() {
                s.spawn(move || {
                    let root = std::env::temp_dir().join(format!("djclone-joint-{}-{i}", std::process::id()));
                    let mut cx = Cx::new(&root, true).unwrap();
                    cx.settings.difficulty = Difficulty::Expert;
                    let level = nearest(a, Difficulty::Expert);
                    let play = Play::new(&mut cx, a, level, Mode::Demo).unwrap();
                    let mut play = play.then(&cx, std::slice::from_ref(b)).near_the_end(9.0);
                    // Many decode at once here, which takes longer than the 9 s that are left.
                    let began = host_time();
                    play.load_next(&cx);
                    let next = &mut play.next.as_mut().unwrap().play;
                    if let State::Loading(rx) = &next.state {
                        next.music = Some(Arc::new(rx.recv().unwrap().unwrap()));
                    }
                    let took = host_time() - began;
                    let limit = host_time() + 60.0;
                    while play.song.id != b.id || play.view < 5.0 {
                        assert!(host_time() < limit, "{} to {} is stuck at {}", a.id, b.id, play.view);
                        std::thread::sleep(std::time::Duration::from_millis(6));
                        cx.audio.update();
                        let go = play.update(&mut cx, 0.007);
                        assert!(matches!(go, Go::Stay), "{} to {} has a break", a.id, b.id);
                    }
                    let s = &play.session;
                    let late = (0..s.chart.notes.len()).filter(|&n| s.note(n).phase == Phase::Missed).count();
                    println!("{} to {}: {} hit, loaded in {took:.1} s", a.id, b.id, s.stats().notes_hit);
                    assert_eq!(late, 0);
                    _ = std::fs::remove_dir_all(root);
                });
            }
        });
    }

    #[test]
    fn the_platter_scratches_slowly_and_throws_the_song_back() {
        let root = std::env::temp_dir().join(format!("djclone-platter-{}", std::process::id()));
        let song = crate::capture::sampler_song(&root.join("songs")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let mut play = Play::new(&mut cx, &song, Difficulty::Hard, Mode::Player).unwrap();
        // 120 BPM: two taps from 0.25 s, then a slow pull from 1 s to 2 s.
        let tap = |i| Note { tick: PPQ / 2 + i * PPQ / 2, lane: Lane::Red, kind: NoteKind::Tap };
        let kind = NoteKind::SlowScratch { len: 2 * PPQ, dir: ScratchDir::Down };
        let mut notes: Vec<Note> = (0..2).map(tap).collect();
        notes.push(Note { tick: 2 * PPQ, lane: Lane::Blue, kind });
        notes.push(Note { tick: 40 * PPQ, ..notes[0] });
        play.chart = Arc::new(Chart { notes, ..Default::default() }.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
        play.highway = Highway::new(play.chart.clone());
        let rules = Rules { rewind_streak: 2, rewind_beats: 4.0, ..Rules::for_difficulty(Difficulty::Hard) };
        play.session = Session::new(play.chart.clone(), rules);
        play.music = Some(Arc::new(crate::app::load_music(&song, None, 48_000).recv().unwrap().unwrap()));
        play.start(&mut cx, 0.3);
        let mut r = Rig { cx, play, platter: vec![], next: 0.0 };

        for t in [0.25, 0.5] {
            r.until(t);
            r.button(Button::Red, true);
            r.button(Button::Red, false);
        }
        assert_eq!(r.play.session.rewinds(), 1, "{:?}", r.play.session.stats());

        // Pulled slowly, which reads as 0 and -2 in turn.
        r.until(0.9);
        r.button(Button::Blue, true);
        r.platter = [0, -2].repeat(200);
        r.until(1.5);
        assert!(r.play.scratched[2] && r.play.gains[2] == 1.0);
        let speed = r.play.hand.speed(host_time());
        assert!((-1.7..-0.4).contains(&speed), "{speed}");
        // The glow does not go out at the zeros.
        for t in 0..10 {
            r.until(1.5 + t as f64 * 0.013);
            assert!(r.play.highway.hand.unwrap() < -0.1 && rub::scoring(&r.play.session).is_some());
        }
        r.until(1.9);
        // Going on fast is still the scratch.
        r.platter = [-4, -6].repeat(6);
        r.until(2.2);
        r.button(Button::Blue, false);
        assert_eq!(r.play.session.note(2).phase, Phase::Hit);
        assert_eq!(r.play.session.rewinds(), 1);
        assert!(!r.play.scratched[2], "let go");

        // Thrown back.
        r.until(2.5);
        assert!(r.play.spin.is_none() && r.play.highway.hand == Some(0.0));
        r.platter = [0, -2, -4, -6, -4, -6, -4, -6, -6, -4, -6, -4, -6, -4, -6, -4, -6, -4, -6, -4, -6, -4, 0].to_vec();
        r.run(|p| p.spin.is_none());
        let from = host_time();
        let back = r.play.session.time();
        assert!((0.55..1.2).contains(&back), "two seconds back: {back}");
        r.run(|p| p.spin.is_some());
        let took = host_time() - from;
        assert!((0.4..1.4).contains(&took), "{took}");
        assert_eq!(r.play.session.rewinds(), 0);
        r.until(back + 0.3);
        assert!((r.cx.audio.clock().rate() - 1.0).abs() < 1e-6);

        // Only one was earned.
        r.platter = [-6; 30].to_vec();
        r.until(back + 0.7);
        assert!(r.play.spin.is_none());

        // The recording comes to the same result, with the slow pull, the rewind and all.
        let replay = std::mem::take(&mut r.play.recorder).finish();
        let mut again = Session::new(r.play.chart.clone(), r.play.session.rules.clone());
        r.play.session.advance(r.play.chart.end + 1.0);
        replay.run(&mut again);
        assert_eq!(again.stats(), r.play.session.stats());
        assert_eq!(again.rewinds(), 0);
        drop(r);
        _ = std::fs::remove_dir_all(root);
    }
}
