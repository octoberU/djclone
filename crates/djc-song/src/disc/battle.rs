//! Battle mixes and the recordings of people who played them, which the computer opponents of the second game replay.
use super::image::be;
use crate::{Song, Source};
use anyhow::{Result, ensure};
use djc_core::battle::Press;
use djc_core::{Difficulty, Lane, PPQ, Tick, Turn};

/// Who has which lane, from `ChunkRemix.xml`. The chart says when each part after the first one begins.
pub(super) fn turns(xml: &str, starts: &[Tick]) -> Result<Vec<Turn>> {
    let document = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}').trim())?;
    let chunks: Vec<_> = document.root_element().children().filter(|n| n.has_tag_name("chunk")).collect();
    // Some mixes have a list, but are not made for battles.
    if chunks.is_empty() || starts.is_empty() {
        return Ok(vec![]);
    }
    ensure!(chunks.len() >= starts.len(), "battle chart has {} parts for {} turns", chunks.len(), starts.len());
    let starts = std::iter::once(0).chain(starts.iter().copied());
    let turns = starts.zip(chunks).map(|(tick, n)| {
        let players = |s: Option<&str>| match s {
            Some("p1") => [true, false],
            Some("p2") => [false, true],
            _ => [true, true],
        };
        let all = players(n.attribute("players"));
        // Each stream can have its own player while both are on.
        let lane = |stream| if all == [true, true] { players(n.attribute(stream)) } else { all };
        Turn {
            tick,
            lanes: [lane("streamA"), lane("streamS"), lane("streamB")],
            checkpoint: n.attribute("checkpoint") == Some("true") && tick > 0,
        }
    });
    Ok(turns.collect())
}

/// How somebody played a mix.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub difficulty: Difficulty,
    /// Share of the notes that were hit.
    pub percent: f32,
    pub presses: Vec<Press>,
}

/// Two bars of silence come before each recording.
const LEAD: f64 = 2.0;
/// Times in the recordings are early by this much.
const EARLY: f64 = 0.01;

/// Difficulty and percentage at the start of a recording. `None` for Beginner, which has no counterpart here.
fn header(bytes: &[u8]) -> Option<(Difficulty, f32)> {
    let difficulty = *Difficulty::ALL.get((be(bytes.get(4..8)?) as usize).checked_sub(1)?)?;
    Some((difficulty, be(bytes.get(8..12)?).min(100) as f32))
}

/// Reads a recording. A bar lasts `bar` seconds.
/// Format reference: shockdude/djhtools, djh_xmk_ais_convert.
pub(super) fn recording(bytes: &[u8], bar: f64) -> Option<Recording> {
    let (difficulty, percent) = header(bytes)?;
    let mut presses = vec![];
    for e in bytes.get(32..)?.as_chunks::<16>().0 {
        let lane = [Lane::Green, Lane::Blue, Lane::Red].get(be(&e[12..]) as usize).copied();
        let time = f32::from_bits(be(&e[4..])) as f64 - LEAD * bar + EARLY;
        // Held, tapped, and scratched in either direction.
        let (0x00 | 0x20 | 0x40 | 0x50 | 0x60, Some(lane), true) = (be(e) >> 16, lane, time.is_finite()) else {
            continue;
        };
        presses.push(Press { time, lane });
    }
    presses.sort_by(|a, b| a.time.total_cmp(&b.time));
    Some(Recording { difficulty, percent, presses })
}

impl Song {
    /// Whether the players take turns in it.
    pub fn is_battle_mix(&self) -> bool {
        self.disc().is_some_and(|mix| mix.files.contains_key(super::CHUNKS))
    }

    /// A recorded run on a difficulty, from the worst one at 0 to the best one at 1.
    pub fn recording(&self, difficulty: Difficulty, level: f32) -> Option<Recording> {
        let files = self.disc()?.files.iter().filter(|f| f.0.ends_with(".AIS")).map(|f| f.1);
        let bar = self.file.tempo.seconds(PPQ * 4) - self.file.tempo.seconds(0);
        let read = |s: &Source| s.read().inspect_err(|e| log::warn!("recording: {e}")).ok();
        let mut all: Vec<_> = files
            .filter_map(read)
            .filter_map(|bytes| Some((header(&bytes)?, bytes)))
            .filter(|((d, _), bytes)| *d == difficulty && bytes.len() > 32)
            .collect();
        all.sort_by(|a, b| a.0.1.total_cmp(&b.0.1));
        let last = all.len().checked_sub(1)?;
        recording(&all[(last as f32 * level.clamp(0.0, 1.0)).round() as usize].1, bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_a_battle_mix_start_at_the_marks_in_its_chart() {
        let xml = "\u{feff}<RemixOrder><chunk players=\"p1\"/><chunk players=\"p2\" checkpoint=\"true\"/>
<chunk players=\"both\" streamA=\"p1\" streamB=\"both\" streamS=\"p2\"/></RemixOrder>";
        let t = turns(xml, &[960, 1920]).unwrap();
        let (one, two, both) = ([true, false], [false, true], [true; 2]);
        assert_eq!(t[0], Turn { tick: 0, lanes: [one; 3], checkpoint: false });
        assert_eq!(t[1], Turn { tick: 960, lanes: [two; 3], checkpoint: true });
        assert_eq!(t[2], Turn { tick: 1920, lanes: [one, two, both], checkpoint: false });
        assert!(turns(xml, &[]).unwrap().is_empty());
        assert!(turns(xml, &[1, 2, 3, 4]).is_err());
    }

    #[test]
    fn recordings_begin_two_bars_before_the_mix() {
        let entry = |kind: u32, time: f32, lane: u32| [kind << 16, time.to_bits(), 0, lane];
        let mut words = vec![7, 4, 83, 0, 0, 0, 0, 0];
        words.extend(entry(0x20, 6.0, 1));
        words.extend(entry(0x80, 6.0, 1));
        words.extend(entry(0x00, 5.0, 2));
        words.extend(entry(0x14f, f32::NAN, 0));
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
        let r = recording(&bytes, 2.0).unwrap();
        assert_eq!((r.difficulty, r.percent), (Difficulty::Expert, 83.0));
        let presses: Vec<_> = r.presses.iter().map(|p| ((p.time * 100.0).round(), p.lane)).collect();
        assert_eq!(presses, [(101.0, Lane::Red), (201.0, Lane::Blue)]);
        assert!(recording(&bytes[..20], 2.0).is_none());
    }
}
