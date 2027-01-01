//! Shown once to players who had put controls on keys of their own before the crossfader got a key for each
//! position. Takes them to the keys if they want.

use super::Patch;
use crate::app::{Cx, Go, Nav, Screen};
use crate::look::{self, Hang};
use crate::settings::Settings;
use crate::street::Spot;
use crate::theme;
use crate::widgets::{Look, button};
use djc_input::FaderKeys;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Face, Rect, vec2};

const TEXT: &str = "The key layout for crossfading has changed since the last update, please rebind your keys.";
const PANEL: Rect = Rect { x: 460.0, y: 400.0, w: 1000.0, h: 400.0 };
const X: f32 = PANEL.x + 60.0;
const RIGHT: f32 = PANEL.x + PANEL.w - 60.0;
const BUTTONS: [(&str, Nav, Rect); 2] = [
    ("REBIND KEYS", Nav::Confirm, Rect { x: RIGHT - 500.0, y: 696.0, w: 260.0, h: 62.0 }),
    ("NOT NOW", Nav::Back, Rect { x: RIGHT - 216.0, y: 696.0, w: 216.0, h: 62.0 }),
];

#[derive(Default)]
pub struct KeysNews {
    t: Timeline,
    clicked: Option<Nav>,
}

impl KeysNews {
    fn draw_board(&mut self, cx: &mut Cx, c: &mut Canvas) {
        for (i, line) in cx.fonts.wrap(Face::Regular, TEXT, 40.0, RIGHT - X).iter().enumerate() {
            let at = vec2(X, 540.0 + 54.0 * i as f32);
            c.text(&mut cx.fonts, Face::Regular, line, at, 40.0, Align::Left, theme::TEXT);
        }
        for (text, nav, r) in BUTTONS {
            let look = if nav == Nav::Confirm { Look::Main } else { Look::Plain };
            if button(c, cx, ("keys-news", text), r, text, look) {
                self.clicked = Some(nav);
            }
        }
    }
}

impl Screen for KeysNews {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if !matches!(nav, Nav::Confirm | Nav::Start | Nav::Back) {
            return Go::Stay;
        }
        // Only an answer counts. Whoever closes the game here sees it again.
        cx.settings.keys_known = Settings::KEYS;
        if nav != Nav::Back {
            cx.settings.input.set_fader_keys(FaderKeys::Three);
            cx.input.configure(cx.settings.input.clone());
        }
        cx.save_settings();
        if nav == Nav::Back {
            return super::pop(cx);
        }
        cx.play_sfx(|s| &s.confirm);
        Go::Replace(Box::new(Patch::at_crossfader(cx)))
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.clicked.take().map_or(Go::Stay, |nav| self.nav(cx, nav))
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        look::street(cx, c, Spot::Settings);
        let (color, seed) = look::accent(Spot::Settings);
        let how = Hang::new(-0.07, t.ease(0.0, 0.55, Ease::OutQuint));
        look::hang(cx, c, PANEL.center(), how, |cx, c| {
            look::slab(c, PANEL, color, seed);
            self.draw_board(cx, c);
            let at = vec2(PANEL.x + 34.0, PANEL.y + 30.0);
            look::banner(c, &mut cx.fonts, "CONTROLS", at, t.ease(0.18, 0.32, Ease::OutCubic), color);
        });
        let [(yes, ..), (no, ..)] = BUTTONS;
        look::hints(cx, c, &[(yes, theme::GREEN, "Enter"), (no, theme::RED, "Esc")]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::MainMenu;
    use super::*;
    use djc_input::Control;

    fn start(file: &str) -> Cx {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut cx = Cx::new(&root, true).unwrap();
        cx.settings = Settings::parse(file);
        cx
    }

    /// Whether the main menu opens something by itself.
    fn told(cx: &mut Cx) -> bool {
        matches!(MainMenu::new().update(cx, 0.01), Go::Push(_))
    }

    /// As the last version saved it, with these on top of the first keys.
    fn old(green: u8, style: &str) -> String {
        format!(
            r#"{{"input":{{"fader_keys":"{style}","bindings":{{"green":{green},"red":83,"blue":68,"fader_left":81,
            "fader_right":69,"effects_left":90,"effects_right":67,"euphoria":87,"rewind":82,"pause":27}}}}}}"#
        )
    }

    #[test]
    fn only_players_with_keys_of_their_own_are_told_and_only_once() {
        for file in [&old(b'A', "tap"), &old(b'A', "hold"), r#"{"master":0.5}"#] {
            assert!(!told(&mut start(file)), "{file}");
        }
        let new = serde_json::to_string(&Settings::default()).unwrap();
        let mut cx = start(&new);
        assert!(!told(&mut cx));
        // Keys that are changed from now on are no reason either.
        cx.settings.input.bindings.put(Control::Green, b'G');
        assert!(!told(&mut start(&serde_json::to_string(&cx.settings).unwrap())));

        for style in ["tap", "hold"] {
            for answer in [Nav::Back, Nav::Confirm] {
                let mut cx = start(&old(b'G', style));
                assert!(told(&mut cx));
                // Closed without an answer, and opened again.
                let mut cx = start(&serde_json::to_string(&cx.settings).unwrap());
                assert!(told(&mut cx));
                let go = KeysNews::default().nav(&mut cx, answer);
                assert!(matches!((answer, go), (Nav::Back, Go::Pop) | (Nav::Confirm, Go::Replace(_))));
                assert!(!told(&mut cx));
                assert!(!told(&mut start(&serde_json::to_string(&cx.settings).unwrap())));
                assert_eq!(cx.settings.input.code(Control::Green), Some(b'G'));
                // Whoever goes there has the new style, and the others keep theirs.
                let kept = style == "hold" && answer == Nav::Back;
                assert_eq!(cx.settings.input.fader_keys, if kept { FaderKeys::Hold } else { FaderKeys::Three });
            }
        }
    }
}
