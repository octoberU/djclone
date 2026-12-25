//! Credits for the program itself. Song credits are not shown here.

use crate::app::{Cx, Go, Nav, Screen};
use crate::look;
use crate::street::Spot;
use crate::theme;
use djc_ui::anim::Timeline;
use djc_ui::{Align, Canvas, Color, Face, Rect, vec2};

enum Line {
    Heading(String),
    Big(String),
    Small(String),
    Gap,
}

pub struct Credits {
    lines: Vec<Line>,
    t: Timeline,
}

impl Credits {
    pub fn new() -> Self {
        let mut lines = vec![Line::Heading("made with".into())];
        for (what, why) in [
            ("Rust", "wgpu, winit, taffy, keyframe, fontdue, symphonia, glam"),
            ("A fan project", "Not for sale, and not connected to the makers of the original game."),
        ] {
            lines.extend([Line::Big(what.into()), Line::Small(why.into()), Line::Gap]);
        }
        lines.push(Line::Small(format!("Version {}", crate::VERSION)));
        Self { lines, t: Timeline::default() }
    }
}

impl Screen for Credits {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        match nav {
            Nav::Back | Nav::Confirm => super::pop(cx),
            _ => Go::Stay,
        }
    }
    fn update(&mut self, _cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        Go::Stay
    }
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let (x, w) = (410.0, 1100.0);
        let t = self.t;
        look::board(cx, c, Spot::Credits, (x, w), "CREDITS", -0.10, &t, |cx, c| {
            c.scope(|c| {
                c.clip(Rect::new(x, 284.0, w, 734.0));
                let mut y = 326.0;
                for l in &self.lines {
                    match l {
                        Line::Heading(t) => {
                            y += 24.0;
                            look::letters(
                                c,
                                &mut cx.fonts,
                                &t.to_uppercase(),
                                vec2(x + 50.0, y),
                                54.0,
                                Align::Left,
                                look::ACID,
                            );
                            y += 66.0;
                        }
                        Line::Big(t) => {
                            c.text(&mut cx.fonts, Face::Bold, t, vec2(x + 50.0, y), 38.0, Align::Left, Color::WHITE);
                            y += 40.0;
                        }
                        Line::Small(t) => {
                            for line in cx.fonts.wrap(Face::Regular, t, 28.0, w - 100.0) {
                                c.text(
                                    &mut cx.fonts,
                                    Face::Regular,
                                    &line,
                                    vec2(x + 50.0, y),
                                    28.0,
                                    Align::Left,
                                    theme::MUTED,
                                );
                                y += 36.0;
                            }
                        }
                        Line::Gap => y += 28.0,
                    }
                }
            });
        });
        look::hints(cx, c, &[("BACK", theme::RED, "Esc")]);
    }
}
