//! The song cards above the rows: tempo, stretch, and the state of the background jobs.

use super::parts::progress;
use crate::app::{Cx, Go, Screen};
use crate::screens::ToolsScreen;
use crate::screens::editor::Editor;
use crate::screens::work::{SongWork, Step};
use crate::widgets::{Look, Number, button, number, text};
use crate::{look, theme};
use djc_edit::mix::{Sound, main_bpm};
use djc_edit::{KEYS, Source, Timed};
use djc_mix::State;
use djc_ui::{Align, Canvas, Color, Face, Rect, vec2};

const Y: f32 = 134.0;
const H: f32 = 90.0;
const CARD: f32 = 752.0;
/// Stretching by more than this is easy to hear, with or without keeping the pitch.
const MUCH: f64 = 0.2;
const GET_TOOLS: &str = "GET TOOLS";

/// Status line of a song with an optional progress bar and button.
struct Status {
    words: String,
    color: Color,
    part: Option<f32>,
    /// Button label.
    act: Option<&'static str>,
}

fn status(source: &Source, work: Option<&SongWork>, fitting: bool, failed: Option<String>) -> Status {
    let plain = |words: &str| Status { words: words.into(), color: look::DUST, part: None, act: None };
    let running =
        |words: &str, part| Status { words: words.into(), color: look::CREAM, part: Some(part), act: Some("CANCEL") };
    if let Some(why) = failed {
        return Status { words: why, color: theme::RED, part: None, act: None };
    }
    let Some(work) = work else { return plain("") };
    match (&work.timing, &work.stems) {
        (Step::Running(job), _) => running(job.stage(), job.part()),
        (Step::Failed(why), _) => Status {
            words: format!("The beat was only guessed: {why}"),
            color: look::ACID,
            part: None,
            act: Some("TRY AGAIN"),
        },
        (_, Step::Running(job)) if !source.stems || job.part() > 0.0 => running(job.stage(), job.part()),
        (_, Step::Failed(why)) => {
            Status { words: format!("No stems: {why}"), color: look::ACID, part: None, act: Some("TRY AGAIN") }
        }
        _ if fitting => plain("Fitting the song to the tempo…"),
        (Step::Off, _) if source.timed == Timed::Guess => Status {
            words: "The beat is only a guess".into(),
            color: look::ACID,
            part: None,
            act: Some(if work.finds_beats { "FIND BEAT" } else { GET_TOOLS }),
        },
        (_, Step::Off) => Status {
            words: "Not split into stems".into(),
            color: look::DUST,
            part: None,
            act: Some(if work.splits_songs { "GET STEMS" } else { GET_TOOLS }),
        },
        _ if !source.unsure.is_empty() => Status {
            words: "Ready. Check the unsure places with BEAT".into(),
            color: look::ACID,
            part: None,
            act: None,
        },
        _ => plain("Ready"),
    }
}

impl Editor {
    pub(super) fn draw_cards(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let sources = self.doc.project().sources.clone();
        let Some(bpm) = self.doc.project().mix.as_ref().map(|m| m.bpm) else {
            text(
                c,
                cx,
                30.0,
                Y + 50.0,
                24.0,
                look::DUST,
                "This song came finished: four tracks, not the two recordings they were made from. You can listen, mute and solo, and set the crossfades.",
            );
            return;
        };
        for (song, source) in sources.iter().enumerate().take(2) {
            self.draw_card(cx, c, Rect::new(30.0 + song as f32 * (CARD + 10.0), Y, CARD, H), song, source, bpm);
        }
        let r = Rect::new(30.0 + 2.0 * (CARD + 10.0), Y, 1860.0 - 2.0 * (CARD + 10.0), H);
        self.draw_tempo(cx, c, r, bpm);
    }

    fn draw_card(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect, song: usize, source: &Source, bpm: f64) {
        c.rect(r, 0.0, look::sheet().stroke(1.5, look::LINE));
        let color = [theme::GREEN, theme::BLUE][song.min(1)];
        c.rect(Rect::new(r.x, r.y, 6.0, r.h), 0.0, color);
        let x = r.x + 18.0;
        let w = theme::label(c, &mut cx.fonts, ["A", "B"][song.min(1)], vec2(x, r.y + 31.0), 27.0, Align::Left, color);
        let left = x + w + 12.0;
        // Original and played tempo.
        let own = main_bpm(&source.tempo, source.length);
        let speed = bpm / (own * source.fold);
        let words = if (speed - 1.0).abs() < 5e-4 {
            format!("{} BPM", trim(own))
        } else {
            format!("{} BPM, played at {} ({:+.0} %)", trim(own), trim(bpm / source.fold), (speed - 1.0) * 100.0)
        };
        let room = r.right() - 14.0 - cx.fonts.width(Face::Regular, &words, 19.0) - 20.0 - left;
        let title = cx.fonts.fit(Face::Bold, &source.title, 23.0, room);
        theme::label(c, &mut cx.fonts, &title, vec2(left, r.y + 30.0), 23.0, Align::Left, look::CREAM);
        let much = (speed - 1.0).abs() > MUCH;
        let w = c.text(
            &mut cx.fonts,
            Face::Regular,
            &words,
            vec2(r.right() - 14.0, r.y + 29.0),
            19.0,
            Align::Right,
            if much { look::ACID } else { look::DUST },
        );
        if much {
            let tip = "A large change, which can be heard. A tempo between both songs changes each of them less";
            self.mix.tip(cx, Rect::new(r.right() - 14.0 - w, r.y + 10.0, w, 26.0), tip);
        }

        let y = r.y + 44.0;
        const B: f32 = 36.0;
        let keep = Rect::new(x, y, 126.0, B);
        if button(
            c,
            cx,
            ("keep pitch", song),
            keep,
            "KEEP PITCH",
            if source.keep_pitch { Look::On } else { Look::Plain },
        ) {
            self.doc.edit(if source.keep_pitch { "Let the pitch follow the tempo" } else { "Keep the pitch" }, |p| {
                p.sources[song].keep_pitch ^= true
            });
        }
        self.mix.tip(
            cx,
            keep,
            "On: a song that is sped up sounds as high as before. Off: it gets higher, like a record played faster",
        );
        let mut key = source.key as f64;
        let k = Rect::new(keep.right() + 8.0, y, 148.0, B);
        if number(
            c,
            cx,
            ("key", song),
            k,
            &mut key,
            &Number { range: *KEYS.start() as f64..=*KEYS.end() as f64, step: 1.0, decimals: 0, unit: "" },
        ) {
            self.doc
                .edit_merged("Change the key", &format!("key {song}"), |p| p.sources[song].key = key.round() as i32);
        }
        self.mix.tip(cx, k, "Key: play the song higher or lower, in semitones, to fit the other one");
        let beat = Rect::new(k.right() + 8.0, y, 74.0, B);
        if button(c, cx, ("beat", song), beat, "BEAT", if source.unsure.is_empty() { Look::Plain } else { Look::Main })
        {
            self.transport.pause(cx);
            self.open_timing(song);
        }
        self.mix.tip(cx, beat, "Check and correct where the beats of this song are");

        let sounds: Vec<Sound> =
            self.mixture().clips().map(|c| c.sound).filter(|s| matches!(s, Sound::Song(v) if v.song == song)).collect();
        let fitting = sounds.iter().any(|&s| self.state_of(s) == State::Fitting);
        let failed = sounds
            .iter()
            .find_map(|&s| if let State::Failed(why) = self.state_of(s) { Some(why.to_string()) } else { None });
        let status = status(source, self.sound.as_ref().and_then(|s| s.work.get(song)), fitting, failed);
        let left = beat.right() + 16.0;
        let act = Rect::new(r.right() - 122.0, y, 112.0, B);
        let room = if status.act.is_some() { act.x - left - 10.0 } else { r.right() - left - 12.0 };
        let words = match status.part {
            Some(part) if part > 0.0 => format!("{} {:.0} %", status.words, part * 100.0),
            _ => status.words.clone(),
        };
        let shown = cx.fonts.fit(Face::Regular, &words, 18.0, room);
        text(c, cx, left, y + if status.part.is_some() { 15.0 } else { 24.0 }, 18.0, status.color, &shown);
        if let Some(part) = status.part {
            progress(c, Rect::new(left, y + 24.0, room, 8.0), part);
        }
        if shown != words {
            self.mix.tip(cx, Rect::new(left, y, room, B), &words);
        }
        if let Some(name) = status.act
            && button(c, cx, ("song work", song), act, name, Look::Plain)
        {
            if name == GET_TOOLS {
                // The window may be closed from there.
                self.suspend(cx);
                self.go = Go::Push(Box::new(ToolsScreen::new(cx)));
            } else {
                self.work_on(song);
            }
        }
    }

    /// Button of the status line: cancels the running job or starts the missing one.
    fn work_on(&mut self, song: usize) {
        let Some(work) = self.sound.as_mut().and_then(|s| s.work.get_mut(song)) else { return };
        if work.timing.running() {
            work.timing = Step::Off;
        } else if matches!(work.timing, Step::Failed(_)) {
            work.timing = Step::Waiting;
        } else if work.stems.running() {
            work.stems = Step::Off;
        } else if matches!(work.stems, Step::Failed(_)) {
            work.stems = Step::Waiting;
        } else if self.doc.project().sources.get(song).is_some_and(|s| s.timed == Timed::Guess) {
            work.timing = Step::Waiting;
        } else {
            work.stems = Step::Waiting;
        }
    }

    fn draw_tempo(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect, bpm: f64) {
        let fixed = self.doc.project().mix.as_ref().is_some_and(|m| m.fixed);
        let mut to = bpm;
        let n = Rect::new(r.x + 4.0, r.center().y - 18.0, r.w - 98.0, 36.0);
        if number(c, cx, "mix bpm", n, &mut to, &Number { range: 40.0..=300.0, step: 1.0, decimals: 2, unit: "BPM" }) {
            self.doc.edit_merged("Change the tempo", "mix bpm", |p| p.set_mix_bpm(to));
        }
        self.mix.tip(cx, n, "Both songs are sped up or slowed down to this");
        let m = Rect::new(n.right() + 6.0, n.y, r.right() - n.right() - 6.0, 36.0);
        if button(c, cx, "match", m, "MATCH", if fixed { Look::Plain } else { Look::On }) {
            self.doc.edit("Match the faster song", |p| p.match_songs());
        }
        self.mix.tip(cx, m, "Use the tempo of the faster song, so that only the slower one has to change");
    }
}

/// Drops trailing zeros.
fn trim(bpm: f64) -> String {
    let s = format!("{bpm:.2}");
    s.trim_end_matches('0').trim_end_matches('.').into()
}
