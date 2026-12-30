use super::MainMenu;
use crate::app::{Cx, Go, Nav, Screen};
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, MouseButton, Rect, rgb, rgba, vec2};

#[derive(Default)]
pub struct Title {
    t: Timeline,
    clicked: bool,
    heard: bool,
}

impl Screen for Title {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        match nav {
            Nav::Confirm | Nav::Start | Nav::Euphoria => {
                cx.play_sfx(|s| &s.start);
                cx.tune.dip();
                Go::Push(Box::new(MainMenu::new()))
            }
            Nav::Back => Go::Quit,
            _ => Go::Stay,
        }
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        if !std::mem::replace(&mut self.heard, true) {
            // The hit comes `LANDS` seconds into this sound.
            cx.audio.sfx(&cx.sfx.boom, 1.0, 0.0, 1.0);
            cx.tune.dip();
        }
        self.t.tick(dt);
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        self.clicked |= cx.desk.pressed(MouseButton::Left, c.bounds());
        let t = self.t;
        look::street(cx, c, Spot::Title);
        // Seconds until the name hits the wall.
        const LANDS: f32 = 0.42;
        let fall = Ease::InCubic.at(t.t / LANDS);
        let since = t.t - LANDS;
        let shake = if since > 0.0 { (since * 70.0).sin() * 9.0 * (-since * 11.0).exp() } else { 0.0 };
        let middle = vec2(960.0, 470.0);
        c.scope(|c| {
            c.fade((t.t / 0.12).min(1.0)).translate(shake, shake * 0.6);
            let how = Hang { yaw: -0.10 - 0.5 * (1.0 - fall), pitch: 0.05, near: 1500.0 * (1.0 - fall), enter: 1.0 };
            look::hang(cx, c, middle, how, |cx, c| {
                let kick = 1.0 + 0.012 * cx.street.beat() + if since > 0.0 { 0.05 * (-since * 9.0).exp() } else { 0.0 };
                c.scale_at(middle, kick, kick);
                look::logo(c, middle, 1380.0, 95.0);
            });
            look::splash(c, middle, vec2(1150.0, 430.0), since, 11);
        });
        c.scope(|c| {
            let k = t.ease(0.75, 0.35, Ease::OutCubic);
            let glow = 0.5 + 0.5 * (cx.clock * 3.2).sin();
            let text = "PRESS THE GREEN BUTTON";
            let w = cx.fonts.width(Face::Poster, text, 58.0);
            c.rotate_at(vec2(960.0, 930.0), -0.014);
            let r = Rect::centered(vec2(960.0, 928.0), w + 190.0, 104.0);
            look::stroke(c, r.shift(8.0, 10.0), 9.0, k, rgba(0, 0.55), rgba(0, 0.55));
            look::stroke(c, r, 9.0, k, rgb(0x14862a), rgb(0x0c5c1e));
            c.fade(t.ease(0.95, 0.3, Ease::OutCubic));
            look::letters(
                c,
                &mut cx.fonts,
                text,
                vec2(960.0, 950.0),
                58.0,
                Align::Center,
                look::PAPER.mix(Color::WHITE, glow),
            );
        });
        c.scope(|c| {
            c.fade(t.ease(1.1, 0.4, Ease::OutCubic));
            let deck = cx.snapshot();
            let (dot, text) = if deck.connected != 0 {
                (theme::GREEN, "Turntable connected")
            } else if deck.busy {
                (theme::RED, "Another program is using the turntable. Close it, for example RPCS3.")
            } else if deck.denied {
                (theme::RED, "No permission for the turntable. See Read me.txt.")
            } else {
                (rgb(0x8a8a8a), "No turntable found.")
            };
            let w = cx.fonts.width(Face::Regular, text, 28.0);
            look::stroke(
                c,
                Rect::centered(vec2(960.0, 1062.0), w + 190.0, 74.0),
                17.0,
                1.0,
                look::INK.fade(0.86),
                look::INK.fade(0.86),
            );
            c.circle(vec2(960.0 - w / 2.0 - 14.0, 1062.0), 8.0, dot);
            c.text(&mut cx.fonts, Face::Regular, text, vec2(960.0 + 10.0, 1072.0), 28.0, Align::Center, theme::TEXT);
        });
    }
}
