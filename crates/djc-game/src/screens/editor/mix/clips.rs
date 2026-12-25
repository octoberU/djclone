//! Drawing the clips of a row.

use super::{Place, View, color};
use crate::app::Cx;
use crate::look;
use crate::screens::editor::Editor;
use crate::screens::work::Step;
use djc_core::{TempoMap, Tick};
use djc_edit::mix::{Clip, Mix, Row, Sound};
use djc_mix::{State, speeds};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, rgb, rgba, vec2};

/// Height of the title bar of a clip.
pub const TITLE: f32 = 20.0;
const COLUMN: f32 = 2.5;

/// Position in the sound for a mix tick, in ticks from the first bar of the sound.
fn sound_tick(c: &Clip, tick: f64) -> f64 {
    let round = c.span().max(1) as f64;
    let passed = (tick - c.at as f64).rem_euclid(round);
    c.from as f64 + if c.reverse { round - passed } else { passed }
}

impl Editor {
    pub(super) fn draw_row(&self, cx: &mut Cx, c: &mut Canvas, view: &View, mix: &Mix, p: &Place) {
        let row = &mix.rows[p.row];
        if p.lane.bottom() < view.lanes.y || p.lane.y > super::FLOOR {
            return;
        }
        let heard = if self.doc.project().mix.is_some() {
            mix.heard(row)
        } else {
            self.mix.finished_gains()[row.lane as usize] > 0.0
        };
        for clip in &row.clips {
            self.draw_clip(cx, c, view, mix, row, clip, p.lane, heard && !clip.mute);
        }
        self.shade(c, view, row, p.lane);
        c.rect(Rect::new(p.lane.x, p.lane.bottom() - 1.0, p.lane.w, 1.5), 0.0, look::LINE);
    }

    #[expect(clippy::too_many_arguments)]
    fn draw_clip(
        &self,
        cx: &mut Cx,
        c: &mut Canvas,
        view: &View,
        mix: &Mix,
        row: &Row,
        clip: &Clip,
        lane: Rect,
        heard: bool,
    ) {
        let (x0, x1) = (view.x(clip.at as f64), view.x(clip.end() as f64));
        if x1 < view.lanes.x || x0 > view.lanes.right() {
            return;
        }
        let r = Rect::new(x0, lane.y + 3.0, (x1 - x0).max(2.0), lane.h - 7.0);
        let on = self.mix.selection.contains(&clip.id);
        let tint = color(clip.lane.unwrap_or(row.lane));
        let tint = if heard { tint } else { tint.mix(rgb(0x606060), 0.75) };
        let edge = if on { rgb(0xffffff) } else { tint.scale(0.8) };
        c.scope(|c| {
            if !heard {
                c.fade(0.55);
            }
            c.rect(r, 3.0, Paint::from(tint.scale(0.2)).stroke(if on { 2.5 } else { 1.5 }, edge));
            c.rect(
                Rect::new(r.x + 1.0, r.y + 1.0, (r.w - 2.0).max(1.0), TITLE - 2.0),
                2.0,
                tint.scale(if on { 0.75 } else { 0.5 }),
            );
            let body = Rect::new(r.x, r.y + TITLE, r.w, r.h - TITLE);
            self.draw_wave(cx, c, view, clip, body, tint.scale(0.9));
            // Start of each repeat.
            if clip.repeat.is_some() {
                let round = clip.span().max(1);
                if round as f32 * view.zoom > 3.0 {
                    for t in (clip.at + round..clip.end()).step_by(round as usize) {
                        c.rect(Rect::new(view.x(t as f64) - 1.0, r.y, 2.0, r.h), 0.0, rgba(0xffffff, 0.5));
                    }
                }
            }
            for (from, to) in
                [(x0, view.x((clip.at + clip.fade_in) as f64)), (x1, view.x((clip.end() - clip.fade_out) as f64))]
            {
                if (to - from).abs() > 1.0 {
                    let (a, b) = (vec2(from, r.bottom() - 1.0), vec2(to, body.y));
                    c.line(a, b, 2.0, rgba(0xffffff, 0.8));
                }
            }
            // Keep the name visible while part of the clip is.
            let left = r.x.max(view.lanes.x);
            let room = r.right().min(view.lanes.right()) - left - 14.0;
            if room > 24.0 {
                let mut name = self.sound_name(mix, clip.sound);
                for (yes, word) in [(clip.mute, "muted"), (clip.reverse, "backwards"), (clip.repeat.is_some(), "loop")]
                {
                    if yes {
                        name = format!("{name} ({word})");
                    }
                }
                let name = cx.fonts.fit(Face::Bold, &name, 15.0, room);
                c.text(&mut cx.fonts, Face::Bold, &name, vec2(left + 7.0, r.y + 15.0), 15.0, Align::Left, look::CREAM);
            }
        });
    }

    fn draw_wave(&self, cx: &mut Cx, c: &mut Canvas, view: &View, clip: &Clip, r: Rect, color: Color) {
        let (from, to) = (r.x.max(view.lanes.x), r.right().min(view.lanes.right()));
        let columns = ((to - from) / COLUMN).max(0.0) as usize;
        let (mid, half) = (r.center().y, r.h * 0.46);
        let gain = clip.gain;
        let mut column = |x: f32, (lo, hi): (f32, f32)| {
            if lo != 0.0 || hi != 0.0 {
                let (lo, hi) = ((lo * gain).max(-1.0), (hi * gain).min(1.0));
                c.rect(Rect::new(x, mid - hi * half, COLUMN - 0.6, ((hi - lo) * half).max(1.0)), 0.0, color);
            }
        };
        let Some(mix) = &self.doc.project().mix else {
            let (Sound::Sample(_), Some(waves)) = (clip.sound, &self.waves) else { return };
            let tempo: &TempoMap = &self.doc.project().song.tempo;
            let Some(wave) = clip
                .lane
                .or(self.mixture().rows.iter().find(|r| r.clips.iter().any(|k| k.id == clip.id)).map(|r| r.lane))
                .and_then(|l| waves.stems[l as usize].as_ref())
            else {
                return;
            };
            for i in 0..columns {
                let x = from + i as f32 * COLUMN;
                column(x, wave.range(tempo.seconds_f(view.tick(x)), tempo.seconds_f(view.tick(x + COLUMN))));
            }
            return;
        };
        let sound = self.sound.as_ref();
        let ready =
            sound.and_then(|s| Some((s.wants.iter().find(|w| w.sound == clip.sound)?, s.materials.get(clip.sound)?)));
        let Some((want, material)) = ready else {
            let words = self.waiting_for(clip.sound);
            if to - from > 60.0 {
                let words = cx.fonts.fit(Face::Regular, &words, 18.0, to - from - 16.0);
                c.text(
                    &mut cx.fonts,
                    Face::Regular,
                    &words,
                    vec2(from + 8.0, mid + 6.0),
                    18.0,
                    Align::Left,
                    look::DUST,
                );
            }
            return;
        };
        let parts = speeds(want, material);
        let per_tick = mix.seconds_per_tick();
        let mut at = 0;
        for i in 0..columns {
            let x = from + i as f32 * COLUMN;
            let t = sound_tick(clip, view.tick(x + COLUMN / 2.0)) * per_tick;
            // Neighbouring columns are nearly always in the same part.
            if !parts.get(at).is_some_and(|p| (p.0..p.1).contains(&t)) {
                match parts.iter().position(|p| (p.0..p.1).contains(&t)) {
                    Some(i) => at = i,
                    None => continue,
                }
            }
            let (_, _, start, speed) = parts[at];
            let width = COLUMN as f64 / view.zoom as f64 * per_tick * speed / 2.0;
            let middle = start + speed * t;
            column(x, material.wave.range(middle - width, middle + width));
        }
    }

    /// Why the clip is still silent.
    fn waiting_for(&self, sound: Sound) -> String {
        if let State::Failed(why) = self.state_of(sound) {
            return why.into();
        }
        let work = self
            .sound
            .as_ref()
            .zip(if let Sound::Song(v) = sound { Some(v) } else { None })
            .and_then(|(s, v)| s.work.get(v.song).filter(|_| v.part != djc_edit::mix::Part::Full));
        match work.map(|w| &w.stems) {
            Some(Step::Failed(_) | Step::Off) if work.is_some_and(|w| !w.splits_songs) => {
                "The stems are missing".into()
            }
            Some(Step::Failed(_) | Step::Off) => "The stems are missing. Separate them with the button above".into(),
            Some(Step::Running(_) | Step::Waiting) => "Waiting for the stems…".into(),
            _ => "Loading…".into(),
        }
    }

    /// Darkens the parts silenced by the crossfader.
    fn shade(&self, c: &mut Canvas, view: &View, row: &Row, lane: Rect) {
        let Some(side) = djc_core::Lane::ALL.into_iter().find(|l| l.index() == row.lane as usize) else { return };
        let mix = self.mixture();
        let chart = self.chart();
        let end = view.tick(view.lanes.right());
        for list in [chart.as_ref().map_or(&[][..], |c| &c.fader[..]), &mix.auto] {
            let ends = list.iter().skip(1).map(|f| f.tick as f64).chain([end.max(self.mix_ends().1)]);
            for (f, to) in list.iter().zip(ends).filter(|(f, _)| !f.pos.lane_audible(side)) {
                let (a, b) = (view.x(f.tick as f64).max(view.lanes.x), view.x(to).min(view.lanes.right()));
                if b > a {
                    c.rect(Rect::new(a, lane.y, b - a, lane.h), 0.0, rgba(0x0a0a0a, 0.68));
                }
            }
        }
    }
}

pub fn covers(c: &Clip, tick: f64) -> bool {
    (c.at as f64..c.end() as f64).contains(&tick)
}

/// Clips overlapping a range.
pub fn between(row: &Row, from: Tick, to: Tick) -> impl Iterator<Item = u32> {
    row.clips.iter().filter(move |c| c.at < to && c.end() > from).map(|c| c.id)
}
