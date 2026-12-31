//! Sets up a battle: what decides it, and who plays.

use super::decks::{power, power_color, power_text, powers};
use super::duel::{Control, Player, Setup, draw_power, mode_name};
use super::{List, SongSelect, pop};
use crate::app::{Cx, Go, Nav, Screen};
use crate::highway::palette::TEAMS;
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_core::battle::Mode;
use djc_core::{Difficulty, Power};
use djc_input::{Button, Event, Kind, PS3_SLOT, Source};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, Vec2, rgb, rgba, vec2};

const BOARDS: [Rect; 2] = [Rect::new(96.0, 330.0, 480.0, 600.0), Rect::new(1344.0, 330.0, 480.0, 600.0)];
const MIDDLE: Rect = Rect::new(640.0, 236.0, 640.0, 760.0);
const TOP: f32 = 330.0;
const PITCH: f32 = 84.0;
/// Steps of the computer's skill.
pub const SKILLS: u8 = 5;

pub struct Versus {
    modes: Vec<Mode>,
    list: List,
    t: Timeline,
    /// Seconds since the second player came or went.
    joined: Timeline,
    /// The device that opened this screen.
    first: Source,
    /// Another one that has joined.
    second: Option<Source>,
    difficulty: Difficulty,
    /// The power deck of the second player or the computer, out of those that are unlocked.
    deck: usize,
    /// The device that spoke last.
    last: Source,
    clicked: bool,
}

/// How strong the computer is.
fn level(skill: u8) -> f32 {
    skill as f32 / (SKILLS - 1) as f32
}

fn device_name(source: Source) -> String {
    match source {
        Source::Keyboard => "Keyboard".into(),
        Source::Pad(PS3_SLOT) => "Turntable".into(),
        Source::Pad(n) => format!("Turntable {}", n + 1),
    }
}

/// What decides a mode.
fn rules(mode: Mode) -> &'static str {
    match mode {
        Mode::Checkpoint => "Hit more notes in a checkpoint to win it. More than half of them is a knockout.",
        Mode::DjBattle => "Take turns in a mix made for two. Hit more notes in a checkpoint to win it.",
        Mode::Stars => "Earn more stars. There is one rewind: a long streak earns it, or steals it.",
        Mode::PowerDecks => "A star battle with a power deck for each player.",
        Mode::Streak => "Bank your longest streak with euphoria. You have three banks.",
        Mode::Accumulator => "Bank streaks with euphoria and add them up. You have three banks.",
    }
}

impl Versus {
    pub fn new(cx: &mut Cx) -> Self {
        // Only the second game has mixes made for two.
        let two = cx.library.songs.iter().any(|s| s.is_battle_mix());
        let decks = cx.library.campaigns.iter().any(|c| !c.decks.is_empty());
        let there = |m: &Mode| match m {
            Mode::DjBattle => two,
            Mode::PowerDecks => decks,
            _ => true,
        };
        let modes: Vec<Mode> = Mode::ALL.into_iter().filter(there).collect();
        let first = cx.controller.map_or(Source::Keyboard, Source::Pad);
        Self {
            list: List::new(modes.len()),
            modes,
            t: Timeline::default(),
            joined: Timeline { t: 9.0 },
            first,
            second: None,
            difficulty: cx.settings.difficulty,
            deck: any(cx),
            last: first,
            clicked: false,
        }
    }

    /// For captures: with a mode selected.
    pub fn with_mode(mut self, mode: Mode) -> Self {
        self.list.jump(self.modes.iter().position(|m| *m == mode).unwrap_or(0));
        self
    }

    /// For captures.
    pub fn joined(mut self, source: Source) -> Self {
        self.second = Some(source);
        self
    }

    fn mode(&self) -> Mode {
        self.modes[self.list.index]
    }

    /// Nobody can play with power decks before there is one.
    fn locked(&self, cx: &Cx) -> bool {
        self.mode() == Mode::PowerDecks && powers(cx).is_empty()
    }

    fn setup(&self, cx: &Cx) -> Setup {
        let all = if self.mode() == Mode::PowerDecks { powers(cx) } else { vec![] };
        let second = all.get(self.deck % all.len().max(1)).copied();
        let one = Player {
            name: cx.settings.player.to_uppercase(),
            power: power(cx).filter(|_| !all.is_empty()).or(all.first().copied()),
            difficulty: cx.settings.difficulty,
            control: if self.second.is_some() { Control::Device(self.first) } else { Control::Any },
        };
        let two = match self.second {
            Some(source) => {
                let control = Control::Device(source);
                Player { name: "PLAYER 2".into(), difficulty: self.difficulty, control, power: second }
            }
            None => Player {
                name: "COMPUTER".into(),
                difficulty: cx.settings.difficulty,
                control: Control::Cpu(level(cx.settings.skill)),
                power: second,
            },
        };
        Setup { mode: self.mode(), players: [one, two] }
    }

    fn leave(&mut self, cx: &mut Cx) {
        self.second = None;
        self.joined.restart();
        cx.play_sfx(|s| &s.back);
    }

    fn draw_player(&self, cx: &mut Cx, c: &mut Canvas, who: usize, setup: &Setup) {
        let (r, p, team) = (BOARDS[who], &setup.players[who], TEAMS[who]);
        look::slab(c, r, team, 4.0 + 5.0 * who as f32);
        let m = r.center().x;
        let pop = if who == 1 { self.joined.pulse(0.0, 0.4) } else { 0.0 };
        look::raised(c, vec2(m, r.y + 220.0), 40.0 + 160.0 * pop, |c| {
            let turn = cx.clock * 3.49 + who as f32;
            let label = p.power.map_or(team, power_color);
            theme::record(c, vec2(m, r.y + 220.0), 132.0, turn, 1.0, label.mix(Color::WHITE, 0.4 * pop));
        });
        if let Some(power) = p.power {
            look::raised(c, vec2(m, r.y + 330.0), 90.0, |c| draw_power(cx, c, power, vec2(m, r.y + 330.0), 34.0));
        }
        let at = vec2(m, r.y + 412.0);
        let device = match (who, self.second) {
            (0, _) => Some(self.first),
            (_, second) => second,
        };
        match device {
            Some(d) => _ = c.text(&mut cx.fonts, Face::Bold, &device_name(d), at, 30.0, Align::Center, look::PAPER),
            None => self.draw_join(cx, c, at),
        }
        // Four charts, as in the song list.
        let cell = (r.w - 60.0 + 8.0) / 4.0;
        for (i, d) in Difficulty::ALL.into_iter().enumerate() {
            let at = Rect::new(r.x + 30.0 + cell * i as f32, r.y + 440.0, cell - 8.0, 62.0);
            let color = theme::difficulty(d);
            let on = d == p.difficulty;
            if on {
                c.rect(at, 0.0, Paint::vertical(color.scale(0.9), color.scale(0.55)).glow(14.0, color.fade(0.30)));
            } else {
                c.rect(at, 0.0, Paint::from(rgb(0x151515)).stroke(2.0, rgb(0x3a3a3a)));
            }
            let ink = if on { Color::WHITE } else { rgb(0x8a8a8a) };
            c.text(&mut cx.fonts, Face::Bold, d.name(), at.center() + vec2(0.0, 9.0), 25.0, Align::Center, ink);
        }
        let y = r.y + 548.0;
        if let Control::Cpu(_) = p.control {
            c.text(&mut cx.fonts, Face::Bold, "SKILL", vec2(r.x + 32.0, y + 9.0), 27.0, Align::Left, look::PAPER);
            for i in 0..SKILLS {
                let bar = Rect::new(r.x + 150.0 + 61.0 * i as f32, y - 13.0, 53.0, 26.0);
                let paint = if i <= cx.settings.skill {
                    Paint::vertical(team.mix(Color::WHITE, 0.3), team).glow(8.0, team.fade(0.4))
                } else {
                    Paint::from(rgba(0, 0.35)).stroke(2.0, rgb(0x3a3a3a))
                };
                c.rect(bar, 1.0, paint);
            }
        }
        let (name, _) = theme::shrink(&mut cx.fonts, Face::Poster, &p.name, 88.0, 87.0, r.w - 40.0);
        look::banner(c, &mut cx.fonts, &name, vec2(r.x + 30.0, r.y + 30.0), 1.0, team);
    }

    /// How the second player gets in, on the board of the computer.
    fn draw_join(&self, cx: &mut Cx, c: &mut Canvas, at: Vec2) {
        const SIZE: f32 = 25.0;
        let words = ["2ND PLAYER: PRESS", "TO JOIN"];
        let widths = words.map(|w| cx.fonts.width(Face::Bold, w, SIZE));
        let x = at.x - (widths[0] + widths[1] + 66.0) / 2.0;
        let ink = look::PAPER.fade(0.72 + 0.28 * (cx.clock * 3.0).sin());
        c.text(&mut cx.fonts, Face::Bold, words[0], vec2(x, at.y), SIZE, Align::Left, ink);
        let pill = Rect::centered(vec2(x + widths[0] + 33.0, at.y - 9.0), 42.0, 24.0);
        let green = Paint::vertical(theme::GREEN.mix(Color::WHITE, 0.35), theme::GREEN.scale(0.75));
        c.rect(pill, 12.0, green.stroke(2.0, rgba(0xffffff, 0.7)));
        c.text(&mut cx.fonts, Face::Bold, words[1], vec2(x + widths[0] + 66.0, at.y), SIZE, Align::Left, ink);
    }
}

impl Screen for Versus {
    fn input(&mut self, cx: &mut Cx, e: &Event) -> Go {
        if self.second == Some(e.source) && e.kind == Kind::Connected(false) {
            self.leave(cx);
        }
        if let Kind::Button { button, down: true } = e.kind {
            self.last = e.source;
            let joins = matches!(button, Button::Green | Button::Confirm);
            if joins && self.second.is_none() && e.source != self.first {
                self.second = Some(e.source);
                self.difficulty = cx.settings.difficulty;
                self.joined.restart();
                cx.play_sfx(|s| &s.needle);
                // This press does not start anything.
                self.last = e.source;
            }
        }
        Go::Stay
    }

    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        // The second player only has their own board.
        if self.second == Some(self.last) {
            match nav {
                Nav::Left | Nav::Right => self.difficulty = stepped(cx, self.difficulty, nav),
                Nav::Euphoria if self.mode() == Mode::PowerDecks => {
                    self.deck += 1;
                    cx.play_sfx(|s| &s.tick);
                }
                Nav::Back => self.leave(cx),
                _ => {}
            }
            // The next event without a button, such as from the platter, is not theirs.
            self.last = self.first;
            return Go::Stay;
        }
        self.list.nav(cx, nav);
        match nav {
            Nav::Left | Nav::Right => cx.settings.difficulty = stepped(cx, cx.settings.difficulty, nav),
            Nav::Alt if self.second.is_none() => {
                cx.settings.skill = (cx.settings.skill + 1) % SKILLS;
                cx.play_sfx(|s| &s.tick);
            }
            Nav::Euphoria if self.mode() == Mode::PowerDecks => {
                let (all, now) = (powers(cx), self.setup(cx).players[0].power);
                let at = all.iter().position(|p| Some(*p) == now).map_or(0, |i| i + 1);
                if let Some(next) = all.get(at % all.len().max(1)) {
                    cx.settings.deck = Some(*next);
                    cx.play_sfx(|s| &s.tick);
                }
            }
            Nav::Confirm | Nav::Start if self.locked(cx) => cx.play_sfx(|s| &s.miss),
            Nav::Confirm | Nav::Start => {
                cx.play_sfx(|s| &s.confirm);
                cx.save_settings();
                let setup = self.setup(cx);
                return Go::Push(Box::new(SongSelect::for_battle(cx, setup)));
            }
            Nav::Back => {
                cx.save_settings();
                return pop(cx);
            }
            _ => {}
        }
        Go::Stay
    }

    fn resume(&mut self, cx: &mut Cx) {
        self.t.restart();
        // The computer likes a change. A person keeps theirs.
        if self.second.is_none() {
            self.deck = any(cx);
        }
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.joined.tick(dt);
        self.list.tick(dt);
        if std::mem::take(&mut self.clicked) {
            self.last = self.first;
            return self.nav(cx, Nav::Confirm);
        }
        Go::Stay
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        let setup = self.setup(cx);
        look::street(cx, c, Spot::Songs);
        for (who, board) in BOARDS.iter().enumerate() {
            let yaw = if who == 0 { 0.20 } else { -0.20 };
            let enter = t.ease(0.10 + 0.08 * who as f32, 0.55, Ease::OutQuint);
            look::hang(cx, c, board.center(), Hang::new(yaw, enter), |cx, c| {
                self.draw_player(cx, c, who, &setup);
            });
        }
        let enter = t.ease(0.0, 0.5, Ease::OutQuint);
        look::hang(cx, c, MIDDLE.center(), Hang::new(0.02, enter), |cx, c| {
            look::slab(c, MIDDLE, look::PINK, 2.0);
            let view = Rect::new(MIDDLE.x + 22.0, TOP, MIDDLE.w - 44.0, PITCH * self.modes.len() as f32);
            self.clicked |= self.list.mouse(cx, view, TOP, PITCH);
            let row = Rect { h: PITCH, ..view };
            let (modes, list) = (&self.modes, &self.list);
            look::rows(
                c,
                cx,
                list,
                row,
                modes.len(),
                |_| true,
                |c, cx, i, r, near| {
                    let k = t.stagger(i, 0.14, 0.045, 0.35, Ease::OutQuint);
                    c.fade(k).translate(-50.0 * (1.0 - k), 0.0);
                    let size = 50.0 + 6.0 * near;
                    let at = vec2(r.x + 26.0, r.center().y + size * 0.37);
                    let name = mode_name(modes[i]).to_uppercase();
                    let shut = modes[i] == Mode::PowerDecks && powers(cx).is_empty();
                    let color = look::PAPER.scale(if shut { 0.45 } else { 0.72 }).mix(Color::WHITE, near);
                    look::letters(c, &mut cx.fonts, &name, at, size, Align::Left, color);
                    if shut {
                        let ink = rgb(0xa79c8c).mix(Color::WHITE, near);
                        super::campaign::lock(c, vec2(r.right() - 34.0, r.center().y), 32.0, ink);
                    }
                },
            );
            let about = if self.locked(cx) {
                "Win a DJ battle in the DJ Hero 2 campaign to get a power deck.".to_owned()
            } else if let (Mode::PowerDecks, Some(p)) = (self.mode(), setup.players[0].power) {
                format!("{} {}", rules(self.mode()), power_text(p))
            } else {
                rules(self.mode()).to_owned()
            };
            let lines = cx.fonts.wrap(Face::Regular, &about, 29.0, MIDDLE.w - 80.0);
            c.scope(|c| {
                c.fade(self.list.since / 0.25);
                for (i, line) in lines.iter().enumerate() {
                    let at = vec2(MIDDLE.x + 40.0, 868.0 + 38.0 * i as f32);
                    c.text(&mut cx.fonts, Face::Regular, line, at, 29.0, Align::Left, look::CREAM);
                }
            });
            let k = t.ease(0.18, 0.32, Ease::OutCubic);
            look::banner(c, &mut cx.fonts, "BATTLE", vec2(MIDDLE.x + 34.0, MIDDLE.y + 26.0), k, look::PINK);
        });
        let mut hints = vec![("BACK", theme::RED, "Esc")];
        if !self.locked(cx) {
            hints.insert(0, ("PICK A MIX", theme::GREEN, "Enter"));
        }
        if self.mode() == Mode::PowerDecks && powers(cx).len() > 1 {
            hints.push(("DECK", Color::WHITE, look::EUPHORIA_KEY));
        }
        if self.second.is_none() {
            hints.push(("SKILL", theme::BLUE, look::BLUE_KEY));
        }
        if cx.controller.is_none() {
            hints.push(("DIFFICULTY", Color::WHITE, "Left / Right"));
        }
        look::hints(cx, c, &hints);
    }
}

/// A power deck for the computer.
fn any(cx: &Cx) -> usize {
    if cx.offline { 1 } else { (djc_platform::host_time() * 1000.0) as usize % Power::ALL.len() }
}

fn stepped(cx: &mut Cx, d: Difficulty, nav: Nav) -> Difficulty {
    let step = if nav == Nav::Left { -1 } else { 1 };
    let i = (d as usize).saturating_add_signed(step).min(Difficulty::ALL.len() - 1);
    if i != d as usize {
        cx.play_sfx(|s| &s.tick);
    }
    Difficulty::ALL[i]
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_song::{Campaign, Club, PowerDeck, Set, SetKind};

    #[test]
    fn a_battle_with_power_decks_needs_one() {
        let root = std::env::temp_dir().join(format!("djclone-versus-{}", std::process::id()));
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        assert!(!Versus::new(&mut cx).modes.contains(&Mode::PowerDecks), "only the second game has them");
        let set = Set {
            id: "clash".into(),
            name: "CLASH".into(),
            needs: 0,
            kind: SetKind::DjBattle,
            mixes: vec!["mix".into()],
            opponent: None,
        };
        let deck = |power| PowerDeck { power, set: "clash".into() };
        let decks = vec![deck(Power::Rewind), deck(Power::Multiplier)];
        let c = Campaign { game: 2, clubs: vec![Club { sets: vec![set], ..Default::default() }], decks };
        cx.library.campaigns = vec![c.clone()];
        let mut s = Versus::new(&mut cx).with_mode(Mode::PowerDecks);
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Stay));
        cx.progress.add(&c, "clash", "mix", djc_core::Difficulty::Easy, 1).unwrap();
        let powers = |s: &Versus, cx: &Cx| s.setup(cx).players.map(|p| p.power);
        assert_eq!(powers(&s, &cx)[0], Some(Power::Rewind), "the first one, before the player has chosen");
        s.nav(&mut cx, Nav::Euphoria);
        assert_eq!((powers(&s, &cx)[0], cx.settings.deck), (Some(Power::Multiplier), Some(Power::Multiplier)));
        // The second player has a choice of their own.
        let mut s = s.joined(Source::Pad(1));
        let before = powers(&s, &cx);
        s.last = Source::Pad(1);
        s.nav(&mut cx, Nav::Euphoria);
        let after = powers(&s, &cx);
        assert!(after[0] == before[0] && after[1] != before[1]);
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Push(_)));
        let s = s.with_mode(Mode::Stars);
        assert_eq!(powers(&s, &cx), [None; 2], "nobody has one in the other modes");
        _ = std::fs::remove_dir_all(root);
    }
}
