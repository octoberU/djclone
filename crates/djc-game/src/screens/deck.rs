//! Turntable test. Lights up every control as it is used and ticks it off.

use crate::app::{Cx, Go, Screen};
use crate::theme;
use djc_core::FaderPos;
use djc_input::{Button, Event, Kind, PS3_SLOT};
use djc_ui::anim::{Ease, Spring, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Pattern, Rect, ShapeKind, Vec2, rgb, rgba, vec2};
use std::collections::{HashMap, VecDeque};

/// Seconds to hold red to leave. A tap has to light the button instead.
const LEAVE: f32 = 1.2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Check {
    Press(Button),
    PlatterForward,
    PlatterBack,
    FaderLeft,
    FaderCenter,
    FaderRight,
    Dial,
}

const CHECKS: [(Check, &str); 16] = [
    (Check::Press(Button::Green), "Green"),
    (Check::Press(Button::Red), "Red"),
    (Check::Press(Button::Blue), "Blue"),
    (Check::Press(Button::Euphoria), "Euphoria"),
    (Check::PlatterForward, "Platter forward"),
    (Check::PlatterBack, "Platter back"),
    (Check::FaderLeft, "Fader left"),
    (Check::FaderCenter, "Fader middle"),
    (Check::FaderRight, "Fader right"),
    (Check::Dial, "Effects dial"),
    (Check::Press(Button::Start), "Start"),
    (Check::Press(Button::Select), "Select"),
    (Check::Press(Button::Up), "D-pad up"),
    (Check::Press(Button::Down), "D-pad down"),
    (Check::Press(Button::Left), "D-pad left"),
    (Check::Press(Button::Right), "D-pad right"),
];

pub struct DeckTest {
    t: Timeline,
    down: HashMap<Button, bool>,
    glow: HashMap<Button, f32>,
    seen: Vec<Check>,
    /// Radians, relative only: the controller reports speed, not position.
    angle: f32,
    speed: i32,
    spinning: f32,
    fader: f32,
    zone: FaderPos,
    knob: Spring,
    dial: Option<f32>,
    /// The deck is used turned around. The picture shows it as it stands on the table.
    flipped: bool,
    dial_start: Option<f32>,
    log: VecDeque<(String, f32)>,
    hold: f32,
    complete: Timeline,
}

impl DeckTest {
    pub fn new(flipped: bool) -> Self {
        Self {
            t: Timeline::default(),
            down: HashMap::new(),
            glow: HashMap::new(),
            seen: vec![],
            angle: 0.0,
            speed: 0,
            spinning: 0.0,
            fader: 0.0,
            zone: FaderPos::Center,
            knob: Spring::new(0.0, 12.0, 0.9),
            dial: None,
            dial_start: None,
            flipped,
            log: VecDeque::new(),
            hold: 0.0,
            complete: Timeline::default(),
        }
    }

    fn check(&mut self, c: Check) {
        if !self.seen.contains(&c) {
            self.seen.push(c);
            self.complete.restart();
        }
    }

    fn note(&mut self, text: String) {
        self.log.push_front((text, 0.0));
        self.log.truncate(7);
    }

    fn is_down(&self, b: Button) -> bool {
        self.down.get(&b).copied().unwrap_or(false)
    }

    /// 1 while held, then fading.
    fn lit(&self, b: Button) -> f32 {
        self.glow.get(&b).copied().unwrap_or(0.0)
    }

    pub fn feed(&mut self, e: &Event) {
        match e.kind {
            Kind::Button { button, down } => {
                self.down.insert(button, down);
                if down {
                    self.glow.insert(button, 1.0);
                    self.check(Check::Press(button));
                }
                self.note(format!("{button:?} {}", if down { "down" } else { "up" }));
            }
            Kind::Platter { raw, dt } => {
                // Counts per turn are not documented; 1.6 looks about right.
                self.angle += self.speed as f32 * dt * 1.6 * if self.flipped { -1.0 } else { 1.0 };
                if raw != 0 && self.speed.signum() != raw.signum() {
                    self.note(format!("Platter {}", if raw > 0 { "forward" } else { "back" }));
                }
                self.speed = raw;
                match raw.signum() {
                    1 => self.check(Check::PlatterForward),
                    -1 => self.check(Check::PlatterBack),
                    _ => {}
                }
                self.spinning = if raw != 0 { 1.0 } else { self.spinning };
            }
            Kind::Fader { position, zone, .. } => {
                // The input layer mirrors the fader when flipped. Undo that to show the physical side.
                let (position, zone) = match (self.flipped, zone) {
                    (false, zone) => (position, zone),
                    (true, FaderPos::Left) => (-position, FaderPos::Right),
                    (true, FaderPos::Right) => (-position, FaderPos::Left),
                    (true, zone) => (-position, zone),
                };
                self.fader = position;
                if zone != self.zone || self.log.is_empty() {
                    self.note(format!("Crossfader {}", format!("{zone:?}").to_lowercase()));
                }
                self.zone = zone;
                self.check(match zone {
                    FaderPos::Left => Check::FaderLeft,
                    FaderPos::Center => Check::FaderCenter,
                    FaderPos::Right => Check::FaderRight,
                });
            }
            Kind::Effects(v) => {
                // The first report only tells where the dial happens to be.
                let start = *self.dial_start.get_or_insert(v);
                if (v - start).abs() > 0.05 {
                    self.check(Check::Dial);
                }
                self.dial = Some(v);
            }
            Kind::Key { .. } | Kind::Mouse { .. } => {}
            Kind::Connected(on) => {
                self.note(if on { "Turntable connected" } else { "Turntable disconnected" }.into());
            }
        }
    }
}

impl Screen for DeckTest {
    fn quiet(&self) -> bool {
        true
    }

    fn raw(&self) -> bool {
        true
    }

    fn input(&mut self, cx: &mut Cx, e: &Event) -> Go {
        self.feed(e);
        // Escape on the keyboard is not part of the deck, so it leaves at once.
        if matches!(e.kind, Kind::Button { button: Button::Back, down: true }) {
            return super::pop(cx);
        }
        Go::Stay
    }

    fn suspend(&mut self, _cx: &mut Cx) {
        self.down.clear();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.complete.tick(dt);
        for (b, g) in &mut self.glow {
            if !self.down.get(b).copied().unwrap_or(false) {
                *g *= (-dt * 9.0).exp();
            }
        }
        if self.speed == 0 {
            self.spinning *= (-dt * 6.0).exp();
        }
        self.knob.target = self.fader;
        self.knob.tick(dt);
        self.log.iter_mut().for_each(|l| l.1 += dt);
        self.hold = if self.is_down(Button::Red) { self.hold + dt } else { 0.0 };
        if self.hold > LEAVE { super::pop(cx) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let k = self.t.ease(0.0, 0.5, Ease::OutQuint);
        c.scope(|c| {
            c.fade(k);
            theme::tag(c, &mut cx.fonts, "test turntable", vec2(90.0, 74.0), 46.0);
            c.scope(|c| {
                // Top level with the list on the right.
                c.translate(-60.0 * (1.0 - k), -62.0);
                self.draw_mixer(cx, c);
                self.draw_platter(cx, c);
            });
            c.scope(|c| {
                c.translate(60.0 * (1.0 - k), 0.0);
                self.draw_panel(cx, c);
            });
        });
    }
}

fn body() -> Paint {
    Paint::vertical(rgb(0x262629), rgb(0x131315))
        .pattern(Pattern::Hatch(16.0, 0.012))
        .stroke(3.0, rgb(0x47474b))
        .shadow(0.0, 18.0, 40.0, rgba(0, 0.8))
}

impl DeckTest {
    fn button(&self, c: &mut Canvas, at: Vec2, r: f32, b: Button, color: Color) {
        let lit = self.lit(b);
        let push = if self.is_down(b) { 3.0 } else { 0.0 };
        c.circle(at + vec2(0.0, 6.0), r + 5.0, rgb(0x0a0a0a));
        c.circle(at, r + 5.0, Paint::vertical(rgb(0x9a9a9a), rgb(0x3a3a3a)));
        let at = at + vec2(0.0, push);
        let face = Paint::vertical(
            color.scale(0.28).mix(color.mix(Color::WHITE, 0.55).scale(1.25), lit),
            color.scale(0.18).mix(color.scale(1.1), lit),
        );
        c.circle(at, r, face.glow(46.0, color.fade(lit)).stroke(2.0, rgba(0, 0.5)));
        c.ellipse(
            at - vec2(0.0, r * 0.45),
            r * 0.55,
            r * 0.24,
            Paint::from(rgba(0xffffff, 0.10 + 0.25 * lit)).soft(4.0),
        );
    }

    fn draw_mixer(&self, cx: &mut Cx, c: &mut Canvas) {
        let r = Rect::new(90.0, 250.0, 430.0, 780.0);
        c.rect(r, 26.0, body());
        let label = |c: &mut Canvas, cx: &mut Cx, text: &str, x: f32, y: f32| {
            c.text(&mut cx.fonts, Face::Bold, text, vec2(x, y), 23.0, Align::Center, rgb(0x9a9a9e));
        };

        let at = vec2(198.0, 392.0);
        let v = self.dial.unwrap_or(0.0);
        c.arc(at, 78.0, 8.0, -0.375, 0.75, rgba(0xffffff, 0.09));
        if self.dial.is_some() {
            let (from, sweep) = if v < 0.0 { (0.375 * v, -0.375 * v) } else { (0.0, 0.375 * v) };
            c.arc(at, 78.0, 8.0, from, sweep.max(0.004), Paint::from(theme::LIME).glow(14.0, theme::LIME.fade(0.5)));
        }
        c.shape(ShapeKind::Metal, Rect::centered(at, 116.0, 116.0), 58.0, [0.78, 0.0, 0.0, 0.0], rgb(0xd8d8d8));
        c.circle(at, 46.0, Paint::vertical(rgb(0x3a3a3c), rgb(0x1a1a1c)));
        c.scope(|c| {
            c.rotate_at(at, v * 0.75 * std::f32::consts::PI);
            c.rect(
                Rect::new(at.x - 4.0, at.y - 50.0, 8.0, 32.0),
                4.0,
                if self.dial.is_some() { theme::LIME } else { rgb(0x777777) },
            );
        });
        label(c, cx, "EFFECTS", at.x, 508.0);

        let at = vec2(406.0, 392.0);
        self.button(c, at, 46.0, Button::Euphoria, rgb(0x5a7cff));
        label(c, cx, "EUPHORIA", at.x, 508.0);

        // D-pad, start and select are under the lid on the real controller.
        let lid = Rect::new(120.0, 546.0, 370.0, 208.0);
        c.rect(lid, 14.0, Paint::from(rgb(0x0e0e10)).stroke(2.0, rgb(0x34343a)));
        let pad = vec2(222.0, 650.0);
        c.rect(Rect::centered(pad, 156.0, 54.0), 9.0, rgb(0x2c2c30));
        c.rect(Rect::centered(pad, 54.0, 156.0), 9.0, rgb(0x2c2c30));
        for (b, d, turn) in [
            (Button::Right, vec2(51.0, 0.0), 0.0),
            (Button::Down, vec2(0.0, 51.0), 0.25),
            (Button::Left, vec2(-51.0, 0.0), 0.5),
            (Button::Up, vec2(0.0, -51.0), 0.75),
        ] {
            let lit = self.lit(b);
            let r = Rect::centered(pad + d, 50.0, 50.0);
            c.rect(r, 7.0, Paint::from(theme::LIME.fade(lit * 0.9)).glow(20.0, theme::LIME.fade(lit * 0.7)));
            c.scope(|c| {
                c.rotate_at(pad + d, turn * std::f32::consts::TAU);
                c.shape(
                    ShapeKind::Triangle,
                    Rect::centered(pad + d, 16.0, 20.0),
                    0.0,
                    [0.0; 4],
                    rgb(0x8a8a8a).mix(theme::INK, lit),
                );
            });
        }
        for (b, name, y) in [(Button::Start, "START", 610.0), (Button::Select, "SELECT", 694.0)] {
            let lit = self.lit(b);
            let r = Rect::centered(vec2(404.0, y), 126.0, 46.0);
            c.rect(
                r,
                23.0,
                Paint::from(rgb(0x2c2c30).mix(theme::LIME, lit))
                    .stroke(2.0, rgb(0x55555c))
                    .glow(20.0, theme::LIME.fade(lit * 0.7)),
            );
            c.text(
                &mut cx.fonts,
                Face::Bold,
                name,
                vec2(404.0, y + 8.0),
                23.0,
                Align::Center,
                rgb(0xb4b4b4).mix(theme::INK, lit),
            );
        }

        let slot = Rect::new(140.0, 888.0, 330.0, 16.0);
        for (i, (zone, name)) in
            [(FaderPos::Left, "LEFT"), (FaderPos::Center, "MIDDLE"), (FaderPos::Right, "RIGHT")].into_iter().enumerate()
        {
            let cell = Rect::new(slot.x + i as f32 * slot.w / 3.0 + 3.0, 790.0, slot.w / 3.0 - 6.0, 30.0);
            let on = self.zone == zone;
            let color = [theme::GREEN, theme::LIME, theme::BLUE][if self.flipped { 2 - i } else { i }];
            c.rect(cell, 4.0, if on { Paint::from(color).glow(14.0, color.fade(0.5)) } else { rgb(0x1c1c1f).into() });
            c.text(
                &mut cx.fonts,
                Face::Bold,
                name,
                vec2(cell.center().x, cell.bottom() - 8.0),
                19.0,
                Align::Center,
                if on { theme::INK } else { rgb(0x6c6c70) },
            );
        }
        c.rect(slot, 8.0, Paint::from(rgb(0x050506)).stroke(2.0, rgb(0x3c3c40)));
        let at = vec2(slot.center().x + self.knob.value * (slot.w / 2.0 - 24.0), slot.center().y);
        c.rect(
            Rect::centered(at, 46.0, 88.0),
            7.0,
            Paint::horizontal(rgb(0xe4e4e4), rgb(0x7c7c7c)).shadow(0.0, 8.0, 14.0, rgba(0, 0.8)),
        );
        c.rect(Rect::centered(at, 5.0, 80.0), 2.0, rgb(0x141414));
        label(c, cx, "CROSSFADER", slot.center().x, 990.0);
    }

    fn draw_platter(&self, cx: &mut Cx, c: &mut Canvas) {
        let at = vec2(900.0, 640.0);
        c.rect(Rect::new(540.0, 250.0, 720.0, 780.0), 26.0, body());
        let r = 330.0;
        let glow = self.spinning;
        let color = if self.speed < 0 { theme::ORANGE.mix(theme::RED, 0.4) } else { theme::LIME };
        c.scope(|c| {
            c.scale_at(at, 1.0 / cx.stretch, 1.0);
            c.circle(at, r + 12.0, Paint::vertical(rgb(0x6a6a6e), rgb(0x242426)).glow(34.0, color.fade(glow * 0.55)));
            c.circle(at, r + 6.0, rgb(0x0a0a0b));
        });
        theme::record(c, at, r, self.angle, cx.stretch, theme::ORANGE);
        c.scope(|c| {
            c.scale_at(at, 1.0 / cx.stretch, 1.0);
            // Strobe marks on the rim turn with the platter.
            for i in 0..48 {
                let a = self.angle + i as f32 * std::f32::consts::TAU / 48.0;
                let big = i % 4 == 0;
                c.circle(
                    at + Vec2::from_angle(a) * (r - 13.0),
                    if big { 5.5 } else { 3.0 },
                    rgb(0x7a1c12).mix(rgb(0xff4a30), glow),
                );
            }
            // Direction and speed.
            if glow > 0.02 {
                let sweep = (self.speed.unsigned_abs() as f32 / 12.0).clamp(0.03, 1.0) * 0.25;
                let start = if (self.speed < 0) != self.flipped { -sweep } else { 0.0 };
                c.arc(
                    at,
                    r + 30.0,
                    9.0,
                    start,
                    sweep,
                    Paint::from(color.fade(glow)).glow(18.0, color.fade(glow * 0.6)),
                );
            }
            for (b, color, x) in [
                (Button::Green, rgb(0x20d83c), -118.0),
                (Button::Red, rgb(0xff3020), 0.0),
                (Button::Blue, rgb(0x2098ff), 118.0),
            ] {
                let x = if self.flipped { -x } else { x };
                self.button(c, at + vec2(x, 208.0 - (x / 118.0).powi(2) * 34.0), 41.0, b, color);
            }
        });
        if self.hold > 0.15 {
            let red = at + vec2(0.0, 208.0);
            c.arc(red, 60.0, 7.0, 0.0, (self.hold / LEAVE).min(1.0), Color::WHITE);
        }
        let text = match self.speed {
            0 => "platter still".to_owned(),
            s => format!("{} {}", if s > 0 { "forward" } else { "back" }, s.abs()),
        };
        c.text(
            &mut cx.fonts,
            Face::Bold,
            &text,
            vec2(1230.0, 1005.0),
            24.0,
            Align::Right,
            if self.speed == 0 { rgb(0x77777c) } else { color },
        );
    }

    fn draw_panel(&self, cx: &mut Cx, c: &mut Canvas) {
        let s = cx.snapshot();
        let (x, w) = (1310.0, 520.0);
        let connected = s.connected != 0;
        let status = match (connected, s.active) {
            (false, _) if s.busy => "Turntable is in use".to_owned(),
            (false, _) if s.denied => "No permission for the turntable".into(),
            (false, _) => "No turntable found".into(),
            (true, None) => "Connected. Press a button.".into(),
            (true, Some(PS3_SLOT)) => "Connected in PS3 mode".into(),
            (true, Some(slot)) if s.xbox_decks & (1 << slot) != 0 => format!("Xbox 360 deck in slot {}", slot + 1),
            (true, Some(slot)) => format!("Connected in slot {}", slot + 1),
        };
        c.circle(
            vec2(x + 12.0, 94.0),
            9.0,
            Paint::from(if connected { theme::GREEN } else { theme::RED })
                .glow(12.0, if connected { theme::GREEN } else { theme::RED }.fade(0.6)),
        );
        c.text(&mut cx.fonts, Face::Bold, &status, vec2(x + 34.0, 104.0), 32.0, Align::Left, theme::TEXT);
        let rates = if connected {
            format!("{:.0} reads and {:.0} changes a second", s.poll_hz, s.packet_hz)
        } else if s.busy {
            "Close the other program that is using it, such as RPCS3.".into()
        } else if s.denied {
            "See Read me.txt.".into()
        } else {
            "The keyboard works here too.".into()
        };
        c.text(&mut cx.fonts, Face::Regular, &rates, vec2(x + 34.0, 140.0), 25.0, Align::Left, theme::MUTED);

        let done = CHECKS.iter().filter(|(k, _)| self.seen.contains(k)).count();
        c.text(
            &mut cx.fonts,
            Face::Bold,
            &format!("{done} of {} working", CHECKS.len()),
            vec2(x, 212.0),
            34.0,
            Align::Left,
            if done == CHECKS.len() { theme::LIME } else { theme::TEXT },
        );
        for (i, (check, name)) in CHECKS.iter().enumerate() {
            let r = Rect::new(x + (i % 2) as f32 * (w / 2.0 + 5.0), 238.0 + (i / 2) as f32 * 48.0, w / 2.0 - 5.0, 42.0);
            let ok = self.seen.contains(check);
            let fresh = if ok && self.seen.last() == Some(check) { self.complete.pulse(0.0, 0.6) } else { 0.0 };
            let fill = if ok { rgb(0x22351a).mix(theme::GREEN, fresh) } else { rgb(0x151516) };
            c.rect(r, 3.0, Paint::from(fill).stroke(1.5, if ok { theme::GREEN.scale(0.8) } else { rgb(0x2e2e30) }));
            c.text(
                &mut cx.fonts,
                Face::Regular,
                name,
                vec2(r.x + 14.0, r.y + 29.0),
                25.0,
                Align::Left,
                if ok { Color::WHITE } else { rgb(0x828286) },
            );
            if ok {
                let p = vec2(r.right() - 26.0, r.center().y + 1.0);
                let tick = Paint::from(theme::LIME);
                c.line(p + vec2(-8.0, 0.0), p + vec2(-2.0, 7.0), 4.0, tick);
                c.line(p + vec2(-2.0, 7.0), p + vec2(9.0, -7.0), 4.0, tick);
            }
        }

        let y = 660.0;
        c.text(&mut cx.fonts, Face::Bold, "Raw values", vec2(x, y), 28.0, Align::Left, theme::TEXT);
        let raw = s.raw;
        let values = [
            ("Platter", raw.platter as f32 / 12.0, raw.platter.to_string()),
            ("Crossfader", raw.fader as f32 / 32768.0, raw.fader.to_string()),
            ("Effects", raw.effects as f32 / 32768.0, raw.effects.to_string()),
        ];
        for (i, (name, v, text)) in values.iter().enumerate() {
            let y = y + 38.0 + i as f32 * 36.0;
            c.text(&mut cx.fonts, Face::Regular, name, vec2(x, y), 24.0, Align::Left, theme::MUTED);
            c.text(&mut cx.fonts, Face::Bold, text, vec2(x + w, y), 24.0, Align::Right, theme::TEXT);
            let track = Rect::new(x + 190.0, y - 12.0, 220.0, 8.0);
            c.rect(track, 4.0, rgba(0xffffff, 0.09));
            let v = v.clamp(-1.0, 1.0) * track.w / 2.0;
            c.rect(Rect::new(track.center().x + v.min(0.0), track.y, v.abs().max(3.0), track.h), 3.0, theme::LIME);
        }
        c.text(
            &mut cx.fonts,
            Face::Regular,
            &format!("Buttons {:#06x}", raw.buttons),
            vec2(x, y + 148.0),
            24.0,
            Align::Left,
            theme::MUTED,
        );

        c.text(&mut cx.fonts, Face::Bold, "Last events", vec2(x, y + 204.0), 28.0, Align::Left, theme::TEXT);
        for (i, (text, age)) in self.log.iter().enumerate() {
            let k = Ease::OutQuint.at(age * 5.0);
            let color = rgb(0x6c6c70).mix(theme::LIME, (1.0 - age * 0.8).clamp(0.0, 1.0));
            c.text(
                &mut cx.fonts,
                Face::Regular,
                text,
                vec2(x + 20.0 * (1.0 - k), y + 238.0 + 29.0 * i as f32),
                24.0,
                Align::Left,
                color.fade(1.0 - i as f32 * 0.1),
            );
        }
        c.text(
            &mut cx.fonts,
            Face::Regular,
            "Hold red, or press Esc, to leave. Wrong direction? Use the reverse options in Settings.",
            vec2(92.0, 1026.0),
            26.0,
            Align::Left,
            theme::MUTED,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_input::Source;

    #[test]
    fn every_control_can_be_ticked_off() {
        let mut d = DeckTest::new(false);
        let mut send = |kind| d.feed(&Event { time: 0.0, source: Source::Pad(0), kind });
        use Button::*;
        for button in [Green, Red, Blue, Euphoria, Start, Select, Up, Down, Left, Right] {
            send(Kind::Button { button, down: true });
            send(Kind::Button { button, down: false });
        }
        for raw in [3, 0, -2] {
            send(Kind::Platter { raw, dt: 0.01 });
        }
        for (position, zone) in [(-1.0, FaderPos::Left), (0.0, FaderPos::Center), (1.0, FaderPos::Right)] {
            send(Kind::Fader { position, zone, delta: 0.0 });
        }
        send(Kind::Effects(0.2));
        assert_eq!(d.seen.len(), CHECKS.len() - 1, "a resting dial does not count");
        d.feed(&Event { time: 0.0, source: Source::Pad(0), kind: Kind::Effects(0.4) });
        assert!(CHECKS.iter().all(|(c, _)| d.seen.contains(c)));
    }
}
