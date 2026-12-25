//! Row headers with name, lane, volume, mute and solo.

use super::parts::{lamp, slider};
use super::{HEADER, Knob, LANES, MixTab, Place, color};
use crate::app::Cx;
use crate::screens::editor::Editor;
use crate::screens::work::Step;
use crate::widgets::text;
use crate::{look, theme};
use djc_edit::mix::{Mix, Part, Route};
use djc_edit::{KEYS, Vocals};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, rgb, rgba, vec2};

pub const LANE_TIPS: [&str; 4] = [
    "Green button: song A. Silent while the crossfader is on B, or when green notes are missed",
    "Red button: samples. Silent when red notes are missed",
    "Blue button: song B. Silent while the crossfader is on A, or when blue notes are missed",
    "No button: always heard, whatever the player does",
];
const LETTERS: [&str; 4] = ["G", "R", "B", "–"];

/// Buttons for the lane of a sound. Returns the one clicked.
pub fn lane_choice(
    c: &mut Canvas,
    cx: &mut Cx,
    tab: &mut MixTab,
    id: u32,
    x: f32,
    y: f32,
    size: f32,
    chosen: Option<Route>,
) -> Option<Route> {
    let mut clicked = None;
    for lane in Route::ALL {
        let i = lane as usize;
        let r = Rect::new(x + i as f32 * (size + 3.0), y, size, size);
        let dark = LANES[i].1.mix(rgb(0x241c27), 0.82);
        if chosen != Some(lane) {
            c.rect(r.grow(1.0), 3.0, dark);
        }
        if lamp(c, cx, ("lane", id, i), r, LETTERS[i], chosen == Some(lane), LANES[i].1) {
            clicked = Some(lane);
        }
        tab.tip(cx, r, LANE_TIPS[i]);
    }
    clicked
}

impl Editor {
    pub(super) fn draw_header(&mut self, cx: &mut Cx, c: &mut Canvas, mix: &Mix, p: &Place, rows: Rect) {
        let row = &mix.rows[p.row];
        let ours = self.doc.project().mix.is_some();
        let r = Rect::new(rows.x, p.lane.y, HEADER - 4.0, p.lane.h - 2.0);
        if r.bottom() < rows.y || r.y > rows.bottom() {
            return;
        }
        let was = cx.desk.blocked;
        // Rows scrolled half out of view must not take clicks meant for what is above them.
        cx.desk.blocked |= !rows.contains(cx.desk.pointer);
        c.rect(r, 0.0, Paint::vertical(rgb(0x2b222e), rgb(0x1c151f)));
        c.rect(Rect::new(r.x, r.y, 6.0, r.h), 0.0, color(row.lane));
        let singer = row.of.filter(|v| ours && v.part == Part::Vocals && self.doc.project().sources.len() > 1);
        let name = self.row_name(mix, row);
        let name = cx.fonts.fit(Face::Bold, &name, 22.0, if singer.is_some() { 130.0 } else { 200.0 });
        theme::label(c, &mut cx.fonts, &name, vec2(r.x + 18.0, r.y + 28.0), 22.0, Align::Left, look::CREAM);

        let (mute, solo) = if ours { (row.mute, row.solo) } else { self.mix.finished[row.lane as usize] };
        let (m, s) =
            (Rect::new(r.right() - 74.0, r.y + 7.0, 31.0, 28.0), Rect::new(r.right() - 38.0, r.y + 7.0, 31.0, 28.0));
        let flip_mute = lamp(c, cx, ("mute", row.id), m, "M", mute, rgb(0xf08a18));
        let flip_solo = lamp(c, cx, ("solo", row.id), s, "S", solo, look::ACID);
        self.mix.tip(cx, m, "Mute: leave this track out of the mix");
        self.mix.tip(cx, s, "Solo: hear only this track while you work. The game still plays all of them");
        if let Some(v) = singer {
            self.draw_vocal_key(cx, c, Rect::new(m.x - 85.0, m.y, 78.0, m.h), v.song);
        }
        if ours {
            let i = p.row;
            if flip_mute {
                self.edit_mix(if mute { "Unmute a track" } else { "Mute a track" }, None, |m| m.rows[i].mute ^= true);
            }
            if flip_solo {
                self.edit_mix("Solo a track", None, |m| m.rows[i].solo ^= true);
            }
            let mut gain = row.gain;
            let v = Rect::new(r.x + 18.0, r.y + 46.0, 96.0, 24.0);
            if slider(c, cx, ("row volume", row.id), v, &mut gain, 0.0..=2.0, 1.0, color(row.lane)) {
                self.edit_mix("Change a track's volume", Some(&format!("volume {}", row.id)), |m| {
                    m.rows[i].gain = gain
                });
            }
            self.mix.tip(cx, v, &format!("Volume: {:.0} %. Double-click for 100 %", gain * 100.0));
            if let Some(lane) = lane_choice(c, cx, &mut self.mix, row.id, r.x + 126.0, r.y + 47.0, 22.0, Some(row.lane))
            {
                self.edit_mix("Change a track's button", None, |m| m.rows[i].lane = lane);
            }
            for (n, (knob, name, tip)) in [
                (Knob::Volume, "VOL", "Draw how the volume changes along the song"),
                (Knob::Filter, "FLT", "Draw a filter sweep: down takes the high notes away, up the low ones"),
            ]
            .into_iter()
            .enumerate()
            {
                let b = Rect::new(r.right() - 97.0 + n as f32 * 46.0, r.y + 46.0, 43.0, 24.0);
                let on = self.mix.curves.get(&row.id) == Some(&knob);
                let used = !if knob == Knob::Volume { &row.volume } else { &row.filter }.is_empty();
                if lamp(c, cx, ("curve", row.id, n), b, name, on, look::ACID) {
                    if on {
                        self.mix.curves.remove(&row.id)
                    } else {
                        self.mix.curves.insert(row.id, knob)
                    };
                }
                if used {
                    c.circle(vec2(b.right() - 4.0, b.y + 4.0), 4.0, look::PINK);
                }
                self.mix.tip(cx, b, tip);
            }
        } else {
            let state = &mut self.mix.finished[row.lane as usize];
            state.0 ^= flip_mute;
            state.1 ^= flip_solo;
        }
        if let Some((knob, area)) = p.curve {
            let h = Rect::new(rows.x, area.y, HEADER - 4.0, area.h - 2.0);
            c.rect(h, 0.0, rgb(0x1a141d));
            c.rect(Rect::new(h.x, h.y, 6.0, h.h), 0.0, color(row.lane).scale(0.5));
            let (name, high, low) = match knob {
                Knob::Volume => ("Volume", "200 %", "0 %"),
                Knob::Filter => ("Filter", "no lows", "no highs"),
            };
            text(c, cx, h.x + 18.0, h.y + 27.0, 21.0, look::CREAM, name);
            let mut side = |y: f32, words: &str, color: Color| {
                _ = c.text(&mut cx.fonts, Face::Regular, words, vec2(h.right() - 8.0, y), 16.0, Align::Right, color)
            };
            side(h.y + 17.0, high, look::DUST);
            side(h.bottom() - 7.0, low, look::DUST);
        }
        c.rect(Rect::new(rows.x, r.bottom(), rows.w, 1.5), 0.0, rgba(0xffffff, 0.12));
        cx.desk.blocked = was;
    }

    /// Toggle that moves the vocals of a song into the key of the other one. The wheel corrects it.
    fn draw_vocal_key(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect, song: usize) {
        let project = self.doc.project();
        let vocals = project.sources[song].vocals;
        let on = vocals != Vocals::Own;
        let shift = project.vocal_shift(song);
        let scales = [project.heard_scale(song), project.heard_scale(1 - song.min(1))];
        let failed = self.sound.as_ref().and_then(|s| {
            s.work.iter().find_map(|w| if let Step::Failed(why) = &w.scale { Some(why.clone()) } else { None })
        });
        let unsure = vocals == Vocals::Match && scales.iter().flatten().any(|s| !s.sure);
        let words = match (on, shift, &failed) {
            (false, ..) => "KEY".into(),
            (_, Some(by), _) => format!("KEY {}{}", signed(by), if unsure { "?" } else { "" }),
            (_, None, Some(_)) => "KEY !".into(),
            (_, None, None) => "KEY …".into(),
        };
        let sung = match shift {
            Some(0) | None => "The vocals are sung as high as they were recorded.".into(),
            Some(by) => format!(
                "The vocals are sung {} semitone{} {}.",
                by.abs(),
                if by.abs() == 1 { "" } else { "s" },
                if by > 0 { "higher" } else { "lower" }
            ),
        };
        let tip = match (vocals, scales, failed) {
            (Vocals::Own, ..) => {
                "Key: move the vocals into the key of the other song. The rest of this song stays as it is".into()
            }
            (Vocals::By(_), ..) => format!("{sung} Changed by hand. Turn the wheel to change it, click for off"),
            (_, [Some(own), Some(other)], _) => format!(
                "This song: {}. The other one: {}. {sung}{} Turn the wheel to change it",
                own.name(),
                other.name(),
                if unsure { " It was hard to tell, so listen to it." } else { "" }
            ),
            (.., Some(why)) => format!("The key could not be found: {why}. Turn the wheel to set it yourself"),
            _ => "Finding the keys of both songs…".into(),
        };
        self.mix.tip(cx, r, &tip);
        let notches = if on { cx.desk.wheel_over(r).round() as i32 } else { 0 };
        if notches != 0 {
            let by = (shift.unwrap_or(0) + notches).clamp(*KEYS.start(), *KEYS.end());
            self.doc.edit_merged("Change the key of the vocals", &format!("vocals {song}"), |p| {
                p.sources[song].vocals = Vocals::By(by)
            });
        }
        if lamp(c, cx, ("vocal key", song), r, &words, on, look::ACID) {
            let (what, to) = if on {
                ("Leave the vocals in their key", Vocals::Own)
            } else {
                ("Match the key of the vocals", Vocals::Match)
            };
            if !on && let Some(sound) = &mut self.sound {
                // Try again.
                sound.work.iter_mut().filter(|w| matches!(w.scale, Step::Failed(_))).for_each(|w| w.scale = Step::Off);
            }
            self.doc.edit(what, |p| p.sources[song].vocals = to);
        }
    }
}

fn signed(by: i32) -> String {
    if by == 0 { "0".into() } else { format!("{by:+}") }
}
