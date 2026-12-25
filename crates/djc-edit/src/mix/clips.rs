use super::{Clip, Mix};
use djc_core::{PPQ, Tick};

/// Minimum length. Anything shorter could not be grabbed again.
const SHORTEST: Tick = PPQ / 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

impl Clip {
    /// The part between two ticks of the first round, as a clip without repeat.
    fn piece(&self, a: Tick, b: Tick) -> Clip {
        let from = if self.reverse { self.from + self.span() - b } else { self.from + a };
        Clip { id: 0, at: self.at + a, len: b - a, from, repeat: None, fade_in: 0, fade_out: 0, ..self.clone() }
    }

    /// Splits the clip into two or three that sound the same together. Unchanged if `at` is outside.
    fn cut(&self, at: Tick) -> Vec<Clip> {
        let t = at.saturating_sub(self.at);
        if t <= 0 || t >= self.len {
            return vec![self.clone()];
        }
        let round = self.span();
        let whole = |at: Tick, len: Tick| {
            // A shortened round of a reversed clip ends before it reaches the beginning of the sound.
            let from = if self.reverse { self.from + round - len.min(round) } else { self.from };
            Clip {
                id: 0,
                at,
                len,
                from,
                repeat: self.repeat.filter(|&r| r < len),
                fade_in: 0,
                fade_out: 0,
                ..self.clone()
            }
        };
        let mut pieces = vec![if t > round { whole(self.at, t) } else { self.piece(0, t) }];
        let (passed, rest) = (t % round, self.len - t);
        if self.repeat.is_none() {
            pieces.push(self.piece(t, self.len));
        } else if passed == 0 {
            pieces.push(whole(at, rest));
        } else {
            // The rest of the round that was cut, then the remaining rounds from the start.
            let left = (round - passed).min(rest);
            pieces.push(Clip { at, ..self.piece(passed, passed + left) });
            if rest > left {
                pieces.push(whole(at + left, rest - left));
            }
        }
        let last = pieces.len() - 1;
        pieces[0].id = self.id;
        pieces[0].fade_in = self.fade_in.min(pieces[0].len);
        pieces[last].fade_out = self.fade_out.min(pieces[last].len);
        pieces
    }
}

impl Mix {
    fn edit_clip(&mut self, id: u32, f: impl FnOnce(&mut Clip)) {
        if let Some(c) = self.rows.iter_mut().flat_map(|r| &mut r.clips).find(|c| c.id == id) {
            f(c);
        }
    }
    pub fn edit_clips(&mut self, ids: &[u32], mut f: impl FnMut(&mut Clip)) {
        self.rows.iter_mut().flat_map(|r| &mut r.clips).filter(|c| ids.contains(&c.id)).for_each(&mut f);
    }

    /// Splits clips without changing the sound.
    pub fn slice(&mut self, ids: &[u32], at: Tick) {
        for row in &mut self.rows {
            row.clips =
                row.clips.iter().flat_map(|c| if ids.contains(&c.id) { c.cut(at) } else { vec![c.clone()] }).collect();
        }
        self.number();
    }

    /// Ids of the clips playing at a tick.
    pub fn under(&self, at: Tick) -> Vec<u32> {
        self.clips().filter(|c| (c.at + 1..c.end()).contains(&at)).map(|c| c.id).collect()
    }

    /// Moves clips in time and between rows as a group, limited to the first and last row.
    pub fn move_clips(&mut self, ids: &[u32], by: Tick, rows: i32) {
        let on = |r: &super::Row| r.clips.iter().any(|c| ids.contains(&c.id));
        let (Some(first), Some(last)) = (self.rows.iter().position(on), self.rows.iter().rposition(on)) else { return };
        let rows = rows.clamp(-(first as i32), (self.rows.len() - 1 - last) as i32);
        let mut moved = vec![];
        for (i, row) in self.rows.iter_mut().enumerate() {
            for mut c in row.clips.extract_if(.., |c| ids.contains(&c.id)) {
                c.at += by;
                moved.push(((i as i32 + rows) as usize, c));
            }
        }
        moved.into_iter().for_each(|(row, c)| self.rows[row].clips.push(c));
    }

    /// Moves one end of a clip to a tick. `within` is the extent of its sound.
    pub fn trim(&mut self, id: u32, edge: Edge, to: Tick, within: (Tick, Tick)) {
        self.edit_clip(id, |c| {
            let longer = match edge {
                Edge::Start => c.at.saturating_sub(to),
                Edge::End => to.saturating_sub(c.end()),
            };
            let mut longer = longer.max(SHORTEST.min(c.len) - c.len);
            if c.repeat.is_none() {
                // In a reversed clip the start of the sound is at the end of the clip.
                let from_start = (edge == Edge::Start) != c.reverse;
                let room = if from_start { c.from - within.0 } else { within.1 - (c.from + c.len) };
                longer = longer.min(room.max(0));
                if from_start {
                    c.from -= longer;
                }
            }
            c.len += longer;
            if edge == Edge::Start {
                c.at -= longer;
            }
            (c.fade_in, c.fade_out) = (c.fade_in.min(c.len), c.fade_out.min(c.len));
        });
    }

    /// Moves the end of a clip, repeating it as often as needed.
    pub fn repeat_to(&mut self, id: u32, to: Tick) {
        self.edit_clip(id, |c| {
            let round = c.span();
            c.len = (to - c.at).max(SHORTEST.min(round));
            if c.len > round {
                c.repeat = Some(round);
            } else {
                if c.reverse {
                    c.from += round - c.len;
                }
                c.repeat = None;
            }
        });
    }

    /// Turns repeating on or off. Turned off, a clip is cut to one round.
    pub fn set_repeat(&mut self, ids: &[u32], on: bool) {
        self.edit_clips(ids, |c| {
            if on {
                c.repeat = c.repeat.or(Some(c.len));
            } else {
                c.len = c.span();
                c.repeat = None;
            }
        });
    }

    pub fn remove(&mut self, ids: &[u32]) {
        self.rows.iter_mut().for_each(|r| r.clips.retain(|c| !ids.contains(&c.id)));
    }

    /// Copies of clips, with the row index of each.
    pub fn take_copy(&self, ids: &[u32]) -> Vec<(usize, Clip)> {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(i, r)| r.clips.iter().filter(|c| ids.contains(&c.id)).map(move |c| (i, c.clone())))
            .collect()
    }

    /// Inserts copies, the first at `at`. Returns the new ids.
    pub fn paste(&mut self, copies: &[(usize, Clip)], at: Tick) -> Vec<u32> {
        let first = copies.iter().map(|(_, c)| c.at).min().unwrap_or(0);
        let mut places = vec![];
        for (row, c) in copies {
            // There may be fewer rows than when it was copied.
            let Some(row) = self.rows.len().checked_sub(1).map(|last| last.min(*row)) else { return vec![] };
            places.push((row, self.rows[row].clips.len()));
            self.rows[row].clips.push(Clip { id: 0, at: c.at - first + at, ..c.clone() });
        }
        self.number();
        places.into_iter().map(|(row, i)| self.rows[row].clips[i].id).collect()
    }

    /// Inserts copies right after the originals. Returns the new ids.
    pub fn duplicate(&mut self, ids: &[u32]) -> Vec<u32> {
        let copies = self.take_copy(ids);
        let end = copies.iter().map(|(_, c)| c.end()).max().unwrap_or(0);
        self.paste(&copies, end)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::mix;
    use super::super::{Part, Sound, Voice};
    use super::*;

    const SONG: Sound = Sound::Song(Voice { song: 0, part: Part::Full });
    const ALL: (Tick, Tick) = (-480, 100_000);

    fn one(at: Tick, len: Tick, from: Tick) -> Mix {
        let mut m = mix().0;
        m.rows[0].clips = vec![Clip { id: 9, ..Clip::new(SONG, at, len, from) }];
        m.rows[1].clips.clear();
        m
    }
    fn set(m: &mut Mix, f: impl Fn(&mut Clip)) {
        m.rows[0].clips.iter_mut().for_each(f);
    }

    /// For every tick of the clips, the tick of the sound that is heard.
    fn heard(m: &Mix) -> Vec<(Tick, Tick)> {
        let mut out = vec![];
        for c in m.clips() {
            for t in 0..c.len {
                let i = t % c.span();
                out.push((c.at + t, c.from + if c.reverse { c.span() - 1 - i } else { i }));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn a_cut_changes_nothing_you_hear() {
        for reverse in [false, true] {
            for repeat in [None, Some(100), Some(130)] {
                for at in [1001, 1050, 1100, 1130, 1200, 1299, 1330, 1399] {
                    let mut m = one(1000, 400, 50);
                    set(&mut m, |c| (c.reverse, c.repeat, c.fade_in, c.fade_out) = (reverse, repeat, 20, 30));
                    let before = heard(&m);
                    m.slice(&[9], at);
                    let clips = &m.rows[0].clips;
                    assert!(clips.len() > 1);
                    assert_eq!(heard(&m), before, "reverse {reverse}, repeat {repeat:?}, cut at {at}: {clips:?}");
                    assert_eq!(
                        (clips[0].id, clips[0].fade_in, clips.last().unwrap().fade_out),
                        (9, 20.min(at - 1000), 30.min(clips.last().unwrap().len))
                    );
                }
            }
        }
        let mut m = one(1000, 400, 50);
        m.slice(&[9], 1000);
        m.slice(&[9], 1400);
        m.slice(&[1], 1200);
        assert_eq!(m.rows[0].clips.len(), 1);
        assert_eq!((m.under(1200), m.under(1000)), (vec![9], vec![]));
    }

    #[test]
    fn trimming_keeps_the_sound_in_place() {
        let mut m = one(1000, 400, 50);
        m.trim(9, Edge::Start, 1100, ALL);
        m.trim(9, Edge::End, 1300, ALL);
        assert_eq!(heard(&m), (100..300).map(|i| (1000 + i, 50 + i)).collect::<Vec<_>>());
        // Limited by the length of the sound and by SHORTEST.
        m.trim(9, Edge::Start, -5000, ALL);
        assert_eq!((m.rows[0].clips[0].at, m.rows[0].clips[0].from), (470, -480));
        m.trim(9, Edge::End, -5000, ALL);
        assert_eq!(m.rows[0].clips[0].len, SHORTEST);

        let mut m = one(1000, 400, 50);
        set(&mut m, |c| c.reverse = true);
        let before = heard(&m);
        m.trim(9, Edge::Start, 1100, ALL);
        m.trim(9, Edge::End, 1300, ALL);
        assert_eq!(heard(&m), before[100..300]);
        m.trim(9, Edge::End, 9000, (0, 400));
        assert_eq!(m.rows[0].clips[0].end(), 1450);
    }

    #[test]
    fn dragging_the_end_repeats() {
        let mut m = one(1000, 400, 50);
        m.repeat_to(9, 2000);
        assert_eq!((m.rows[0].clips[0].len, m.rows[0].clips[0].repeat), (1000, Some(400)));
        m.trim(9, Edge::End, 50_000, ALL);
        assert_eq!(m.rows[0].clips[0].len, 49_000);
        m.repeat_to(9, 1300);
        assert_eq!((m.rows[0].clips[0].len, m.rows[0].clips[0].repeat), (300, None));
        m.set_repeat(&[9], true);
        m.repeat_to(9, 1900);
        m.set_repeat(&[9], false);
        assert_eq!((m.rows[0].clips[0].len, m.rows[0].clips[0].repeat), (300, None));
    }

    #[test]
    fn clips_move_together_and_stay_in_the_rows() {
        let (mut m, _) = mix();
        let (a, b) = (m.rows[0].clips[0].id, m.rows[1].clips[0].id);
        m.move_clips(&[a, b], 480, 5);
        assert_eq!(m.rows.iter().map(|r| r.clips.len()).collect::<Vec<_>>(), [0, 1, 1]);
        assert_eq!((m.clip(a).unwrap().at, m.clip(b).unwrap().at), (0, 120));
        m.move_clips(&[b], 0, -9);
        assert_eq!(m.rows[0].clips[0].id, b);
        m.remove(&[a, b]);
        assert_eq!(m.clips().count(), 0);
    }

    #[test]
    fn copies_keep_their_distance() {
        let mut m = one(1000, 400, 50);
        m.slice(&[9], 1100);
        let ids: Vec<u32> = m.clips().map(|c| c.id).collect();
        let new = m.duplicate(&ids);
        assert_eq!(
            new.iter().map(|&i| (m.clip(i).unwrap().at, m.clip(i).unwrap().from)).collect::<Vec<_>>(),
            [(1400, 50), (1500, 150)]
        );
        let copies = m.take_copy(&new);
        let pasted = m.paste(&copies, 0);
        assert_eq!(pasted.iter().map(|&i| m.clip(i).unwrap().at).collect::<Vec<_>>(), [0, 100]);
        assert_eq!(m.clips().count(), 6);
    }
}
