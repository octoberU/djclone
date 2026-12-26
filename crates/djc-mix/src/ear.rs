//! Listens to the stems of both songs, to find out which moves suit them.

use crate::{Materials, State, Want};
use djc_analysis::Steps;
use djc_edit::Project;
use djc_edit::mix::{Part, Sound};
use djc_edit::moves::{Ear, STEP, Stem, stems};
use std::sync::mpsc::{Receiver, channel};

/// Starts to listen in the background. `None` until every stem is there in its final form.
pub fn listen(project: &Project, wants: &[Want], materials: &Materials) -> Option<Receiver<Ear>> {
    let step = project.mix.as_ref()?.seconds_per_tick() * STEP as f64;
    let mut found = vec![];
    for voice in stems() {
        let sound = Sound::Song(voice);
        let want = wants.iter().find(|w| w.sound == sound)?;
        let material = materials.get(sound).filter(|_| materials.state(sound) == State::Ready)?;
        found.push((voice, want.fit.first_bar, material.clip.clone()));
    }
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut ear = Ear::default();
        std::thread::scope(|s| {
            let jobs: Vec<_> = found
                .iter()
                .map(|(voice, first_bar, clip)| {
                    s.spawn(move || {
                        // The first whole step of the recording.
                        let first = (-first_bar / step).ceil() as i32;
                        let from = first_bar + first as f64 * step;
                        let count = ((clip.seconds() - from) / step).max(0.0) as usize;
                        let s = Steps::new(clip, from, step, count);
                        (*voice, Stem { first, loud: s.loud, start: s.start, hit: s.hit, level: s.level })
                    })
                })
                .collect();
            for (voice, stem) in jobs.into_iter().filter_map(|j| j.join().ok()) {
                ear.0[voice.song][voice.part as usize - Part::Drums as usize] = stem;
            }
        });
        _ = tx.send(ear);
    });
    Some(rx)
}
