//! Mix tools and actions as buttons.

use super::headers::lane_choice;
use super::parts::slider;
use super::{Tool, View};
use crate::app::Cx;
use crate::look;
use crate::screens::editor::Editor;
use crate::widgets::{Look, button, text};
use djc_edit::mix::{BAR, Clip};
use djc_ui::{Canvas, Key, Mods, Rect};

const Y: f32 = 82.0;
const H: f32 = 42.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Act {
    Split,
    Duplicate,
    Mute,
    Reverse,
    Loop,
    Delete,
    All,
    Cut,
    Copy,
    Paste,
}

impl Act {
    pub const ALL: [Act; 10] = [
        Act::Split,
        Act::Duplicate,
        Act::Mute,
        Act::Reverse,
        Act::Loop,
        Act::Delete,
        Act::All,
        Act::Cut,
        Act::Copy,
        Act::Paste,
    ];
    /// Actions with a button: width and tooltip.
    const BUTTONS: [(Act, &'static str, f32, &'static str); 8] = [
        (
            Act::Split,
            "SPLIT",
            78.0,
            "Cut the selected clips at the playhead, or all clips there if none is selected (X)",
        ),
        (Act::Copy, "COPY", 74.0, "Ctrl + C"),
        (Act::Paste, "PASTE", 78.0, "Paste at the playhead (Ctrl + V)"),
        (Act::Duplicate, "REPEAT", 100.0, "Copy the selected clips right behind themselves (Ctrl + D)"),
        (Act::Loop, "LOOP", 70.0, "Play the selected clips over and over. Then drag their top right corner (L)"),
        (Act::Reverse, "REVERSE", 112.0, "Press R"),
        (Act::Mute, "MUTE", 74.0, "Press M"),
        (Act::Delete, "DELETE", 98.0, "Del, or right-click a clip"),
    ];

    pub fn keys(self) -> &'static [(Key, Mods)] {
        match self {
            Act::Split => &[(Key::Char('x'), Mods::NONE)],
            Act::Duplicate => &[(Key::Char('d'), Mods::CTRL)],
            Act::Mute => &[(Key::Char('m'), Mods::NONE)],
            Act::Reverse => &[(Key::Char('r'), Mods::NONE)],
            Act::Loop => &[(Key::Char('l'), Mods::NONE)],
            Act::Delete => &[(Key::Delete, Mods::NONE), (Key::Backspace, Mods::NONE)],
            Act::All => &[(Key::Char('a'), Mods::CTRL)],
            Act::Cut => &[(Key::Char('x'), Mods::CTRL)],
            Act::Copy => &[(Key::Char('c'), Mods::CTRL)],
            Act::Paste => &[(Key::Char('v'), Mods::CTRL)],
        }
    }
}

impl Editor {
    fn picked(&self) -> Vec<Clip> {
        let mix = self.mixture();
        self.mix.selection.iter().filter_map(|&id| mix.clip(id).cloned()).collect()
    }

    pub(super) fn draw_mix_toolbar(&mut self, cx: &mut Cx, c: &mut Canvas, view: &View) {
        let mut x = 30.0;
        for (tool, name, w, tip) in
            [(Tool::Select, "SELECT", 92.0, "Press 1"), (Tool::Slice, "SLICE", 80.0, "Cut clips where you click (2)")]
        {
            let r = Rect::new(x, Y, w, H);
            if button(c, cx, ("mix tool", tool), r, name, if self.mix.tool == tool { Look::On } else { Look::Plain }) {
                self.mix.tool = tool;
            }
            self.mix.tip(cx, r, tip);
            x += w + 6.0;
        }
        x += 14.0;
        let picked = self.picked();
        let ours = self.doc.project().mix.is_some();
        for (act, name, w, tip) in Act::BUTTONS {
            let r = Rect::new(x, Y, w, H);
            let usable = ours
                && match act {
                    Act::Split => true,
                    Act::Paste => !self.mix.copied.is_empty(),
                    _ => !picked.is_empty(),
                };
            let on = !picked.is_empty()
                && match act {
                    Act::Mute => picked.iter().all(|c| c.mute),
                    Act::Reverse => picked.iter().all(|c| c.reverse),
                    Act::Loop => picked.iter().all(|c| c.repeat.is_some()),
                    _ => false,
                };
            if button(
                c,
                cx,
                ("mix act", act),
                r,
                name,
                if !usable {
                    Look::Off
                } else if on {
                    Look::On
                } else {
                    Look::Plain
                },
            ) {
                self.act_mix(cx, act, view);
            }
            self.mix.tip(cx, r, tip);
            x += w + 6.0;
        }
        x += 14.0;
        self.draw_clip_settings(cx, c, x, &picked);
        let mut x = 1890.0;
        for (id, name, w, tip) in [
            ("mix help", "?", 42.0, "Show or hide the guide and the quick starts"),
            (
                "add sound",
                "ADD SOUND",
                146.0,
                "Puts a sound file on the samples track, at the playhead. Or drop one on the window",
            ),
            ("mix fit", "ALL", 56.0, "Show the whole song"),
            ("mix in", "+", 42.0, "Closer (Alt + wheel)"),
            ("mix out", "–", 42.0, "Further away (Alt + wheel)"),
        ] {
            x -= w;
            let r = Rect::new(x, Y, w, H);
            let look = if id == "add sound" && !ours { Look::Off } else { Look::Plain };
            if button(c, cx, id, r, name, look) {
                let now = view.x(self.tempo().ticks(self.transport.at())).clamp(view.lanes.x, view.lanes.right());
                match id {
                    "mix help" => self.mix.guide ^= true,
                    "add sound" => self.pick_sample(cx),
                    "mix fit" => self.fit_view(view.lanes.w),
                    "mix in" => self.zoom_mix(now, view, 1.5),
                    _ => self.zoom_mix(now, view, 1.0 / 1.5),
                }
            }
            self.mix.tip(cx, r, tip);
            x -= 6.0;
        }
        self.end_buttons(cx, c, x - 14.0, Y, H);
    }

    /// Volume and lane of the selected clips.
    fn draw_clip_settings(&mut self, cx: &mut Cx, c: &mut Canvas, x: f32, picked: &[Clip]) {
        let Some(first) = picked.first().filter(|_| self.doc.project().mix.is_some()) else { return };
        let ids = self.mix.selection.clone();
        text(c, cx, x, Y + 27.0, 19.0, look::DUST, "Clip");
        let mut gain = first.gain;
        let r = Rect::new(x + 44.0, Y + 8.0, 120.0, 26.0);
        if slider(c, cx, "clip volume", r, &mut gain, 0.0..=2.0, 1.0, look::ACID) {
            self.edit_mix("Change a clip's volume", Some("clip volume"), |m| m.edit_clips(&ids, |c| c.gain = gain));
        }
        self.mix.tip(cx, r, &format!("Volume of the selected clips: {:.0} %. Double-click for 100 %", gain * 100.0));
        let mix = self.mixture();
        let row = mix.rows.iter().find(|r| r.clips.iter().any(|c| c.id == first.id)).map(|r| r.lane);
        if let Some(lane) = lane_choice(c, cx, &mut self.mix, 0, x + 178.0, Y + 9.0, 25.0, first.lane.or(row)) {
            // Same as the row: no override needed.
            self.edit_mix("Change a clip's button", None, |m| {
                for row in &mut m.rows {
                    let own = (lane != row.lane).then_some(lane);
                    row.clips.iter_mut().filter(|c| ids.contains(&c.id)).for_each(|c| c.lane = own);
                }
            });
        }
    }

    pub(super) fn act_mix(&mut self, cx: &mut Cx, act: Act, view: &View) {
        let ids = self.mix.selection.clone();
        let at = self.snap_mix(cx, self.tempo().ticks(self.transport.at()));
        let playhead = self.tempo().ticks(self.transport.at()).round() as i32;
        if ids.is_empty() && !matches!(act, Act::Split | Act::Paste | Act::All) {
            return;
        }
        match act {
            Act::Split => {
                // Snap to the beat during playback.
                let at = if self.transport.playing() { at } else { playhead };
                let ids = if ids.is_empty() { self.mixture().under(at) } else { ids };
                self.edit_mix("Cut clips", None, |m| m.slice(&ids, at));
            }
            Act::Duplicate => {
                let mut made = vec![];
                self.edit_mix("Repeat clips", None, |m| made = m.duplicate(&ids));
                self.mix.selection = made;
            }
            Act::Mute => {
                let on = !self.picked().iter().all(|c| c.mute);
                self.edit_mix(if on { "Mute clips" } else { "Unmute clips" }, None, |m| {
                    m.edit_clips(&ids, |c| c.mute = on)
                });
            }
            Act::Reverse => self.edit_mix("Reverse clips", None, |m| m.edit_clips(&ids, |c| c.reverse ^= true)),
            Act::Loop => {
                let on = !self.picked().iter().all(|c| c.repeat.is_some());
                self.edit_mix("Loop clips", None, |m| {
                    m.set_repeat(&ids, on);
                    // Start with two rounds, so that the loop is visible.
                    let ends: Vec<(u32, i32)> = m
                        .clips()
                        .filter(|c| on && ids.contains(&c.id))
                        .map(|c| (c.id, c.end() + c.span().min(64 * BAR)))
                        .collect();
                    ends.into_iter().for_each(|(id, to)| m.repeat_to(id, to));
                });
            }
            Act::Delete => self.edit_mix("Delete clips", None, |m| m.remove(&ids)),
            Act::All => self.mix.selection = self.mixture().clips().map(|c| c.id).collect(),
            Act::Cut | Act::Copy => {
                self.mix.copied = self.mixture().take_copy(&ids);
                if act == Act::Cut {
                    self.edit_mix("Cut clips out", None, |m| m.remove(&ids));
                }
            }
            Act::Paste => {
                let copies = self.mix.copied.clone();
                let mut made = vec![];
                self.edit_mix("Paste clips", None, |m| made = m.paste(&copies, at));
                self.mix.selection = made;
                let x = view.x(at as f64);
                if !(view.lanes.x..view.lanes.right()).contains(&x) {
                    self.mix.left = at as f64;
                }
            }
        }
    }
}
