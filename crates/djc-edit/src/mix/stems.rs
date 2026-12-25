use super::{Mix, Part, Row, Sound, Voice};

impl Mix {
    /// Replaces the full row of a song with one row per stem. Each gets a copy of the clips and automation, so the mix
    /// sounds the same. Returns false if there was no such row.
    pub(crate) fn split(&mut self, song: usize) -> bool {
        let full = Voice { song, part: Part::Full };
        let Some(first) = self.rows.iter().position(|r| r.of == Some(full)) else { return false };
        let row = self.rows.remove(first);
        for (i, part) in Part::STEMS.into_iter().enumerate() {
            let mut stem = Row { id: 0, of: Some(Voice { song, part }), ..row.clone() };
            for c in &mut stem.clips {
                // Clips of other sounds stay as they are, in the first stem row only.
                if c.sound == Sound::Song(full) {
                    c.sound = Sound::Song(Voice { song, part });
                    c.id = 0;
                }
            }
            if i > 0 {
                stem.clips.retain(|c| c.id == 0);
            }
            self.rows.insert(first + i, stem);
        }
        self.number();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::mix;
    use super::super::{Clip, Route};
    use super::*;

    #[test]
    fn stems_keep_the_work_done_so_far() {
        let (mut m, _) = mix();
        let id = m.rows[0].clips[0].id;
        m.slice(&[id], 1920);
        m.rows[0].gain = 0.5;
        m.rows[0].volume.set(0, 0.25);
        m.rows[0].clips[1].mute = true;
        let guest = Clip { id: 500, ..Clip::new(Sound::Song(Voice { song: 1, part: Part::Full }), 0, 480, 0) };
        m.rows[0].clips.push(guest.clone());
        let before = m.rows[0].clone();
        assert!(m.split(0));
        assert!(!m.split(0));
        assert_eq!(m.rows.len(), 6);
        for (row, part) in m.rows.iter().zip(Part::STEMS) {
            assert_eq!(
                (row.of, row.lane, row.gain, &row.volume),
                (Some(Voice { song: 0, part }), Route::Green, 0.5, &before.volume)
            );
            let shape = |c: &Clip| (c.at, c.len, c.from, c.mute);
            assert_eq!(
                row.clips.iter().take(2).map(shape).collect::<Vec<_>>(),
                before.clips.iter().take(2).map(shape).collect::<Vec<_>>()
            );
            assert!(row.clips.iter().take(2).all(|c| c.sound == Sound::Song(Voice { song: 0, part })));
        }
        assert_eq!(m.clips().filter(|c| c.id == 500).collect::<Vec<_>>(), [&guest]);
    }
}
