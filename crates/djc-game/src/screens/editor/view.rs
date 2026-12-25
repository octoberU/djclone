//! View tab: the song as in the game, played by the bot.

use super::Editor;
use crate::app::Cx;
use crate::look;
use crate::street::Spot;
use crate::widgets::{Look, button};
use djc_ui::{Align, Canvas, Face, Rect, vec2};

impl Editor {
    pub(super) fn draw_view(&mut self, cx: &mut Cx, c: &mut Canvas) {
        match &self.auto {
            Some((_, auto)) => {
                if cx.settings.backdrop {
                    c.stage = Some(auto.backdrop(self.transport.at()));
                }
                auto.draw(c, &mut cx.fonts, self.transport.at());
                auto.draw_hud(c, &mut cx.fonts, false);
            }
            None => {
                look::dusk(cx, c, Spot::Edit, 0.4);
                _ = c.text(
                    &mut cx.fonts,
                    Face::Regular,
                    "Add a difficulty in Compose first.",
                    vec2(960.0, 600.0),
                    32.0,
                    Align::Center,
                    look::DUST,
                )
            }
        }
    }

    /// The game has no hit sounds, so they are optional here.
    pub(super) fn draw_view_controls(&mut self, cx: &mut Cx, c: &mut Canvas) {
        if button(
            c,
            cx,
            "view hit sounds",
            Rect::new(30.0, 86.0, 160.0, 42.0),
            "Hit sounds",
            if self.view_hits { Look::On } else { Look::Plain },
        ) {
            self.view_hits ^= true;
        }
    }

    /// Opacity of the bars. They fade out during playback until the mouse moves.
    pub(super) fn controls_visible(&self, cx: &Cx) -> f32 {
        if self.transport.playing() && self.asking.is_none() {
            ((2.5 - cx.desk.still) * 3.0).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }
}
