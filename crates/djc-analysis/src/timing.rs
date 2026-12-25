//! Turns the timing points from Mapperatorinator into a tempo map.
//!
//! The tool finds tempos and bars well, but rounds to 10 ms, is slightly early like osu! maps, and sometimes is wrong
//! for a few beats. So the beats are first moved to the nearest attacks, and then fitted with as few tempo changes as
//! possible.

use crate::Attacks;
use djc_audio::Clip;
use djc_core::{PPQ, TempoChange, TempoMap, Tick};
use std::f64::consts::TAU;

/// From `at` on there is a beat every `beat` seconds. A bar starts at `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: f64,
    pub beat: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    /// Tick 0 is the first bar at or after the start of the recording.
    pub tempo: TempoMap,
    /// Where the beat was lost, as start and end in seconds. The user should check these.
    pub unsure: Vec<(f64, f64)>,
}

/// Seconds that osu! timing is early. Measured values were 17 to 33 ms.
const EARLY: f64 = 0.022;
/// Seconds that a beat may be off the fitted tempo.
const CLOSE: f64 = 0.015;
/// Sections with fewer beats than this are errors of the tool.
const STUMBLE: f64 = 3.5;
/// Seconds. Shorter lost parts are not reported, and closer ones are joined.
const NOTABLE: f64 = 4.0;

pub fn read_points(osu: &str) -> Vec<Point> {
    let lines =
        osu.lines().map(str::trim).skip_while(|l| *l != "[TimingPoints]").skip(1).take_while(|l| !l.starts_with('['));
    let point = |line: &str| {
        let part: Vec<&str> = line.split(',').collect();
        // Field 6 is 0 for points that only change the slider speed.
        let sets = part.get(6).is_none_or(|p| p.trim() == "1");
        let (at, beat) = (part.first()?.trim().parse::<f64>().ok()?, part.get(1)?.trim().parse::<f64>().ok()?);
        (sets && at.is_finite() && (150.0..=3000.0).contains(&beat))
            .then_some(Point { at: at / 1000.0, beat: beat / 1000.0 })
    };
    let mut points: Vec<Point> = lines.filter_map(point).collect();
    points.sort_by(|a, b| a.at.total_cmp(&b.at));
    points
}

/// Start, beat length and end.
type Sections = Vec<(f64, f64, f64)>;

struct Beat {
    at: f64,
    /// Counted across gaps.
    index: i64,
    stumble: bool,
}

/// `None` when there are fewer than 16 beats, or no valid tempo comes out.
pub fn tidy(points: &[Point], clip: &Clip) -> Option<Timing> {
    let length = clip.seconds();
    let sections = sections(points, length);
    let attacks = Attacks::new(clip);
    let mut times: Vec<f64> = vec![];
    let mut stumbles = vec![];
    for (from, beat, to) in &sections {
        let count = ((to - from) / beat - 0.25).ceil().max(0.0) as usize;
        times.extend((0..count).map(|i| from + i as f64 * beat));
        stumbles.extend(std::iter::repeat_n((to - from) / beat < STUMBLE, count));
    }
    attacks.pull(&mut times);
    let mut beats = number(&times, &stumbles);
    if beats.len() < 16 {
        return None;
    }
    if let Some(timing) = steady(&beats, &sections, &attacks, length) {
        return Some(timing);
    }
    let lost = beats.iter().filter(|b| b.stumble).map(|b| b.at).collect();
    beats.retain(|b| !b.stumble);
    let line = straighten(&beats);
    let bar = bar_start(&sections, |t| beats[beats.partition_point(|b| b.at < t - 0.1).min(beats.len() - 1)].index);
    let tempo = tempo_map(&line, bar)?;
    Some(Timing { tempo, unsure: stretches(lost, length) })
}

/// Sections between the points. Those in half or double time are converted to the usual tempo.
fn sections(points: &[Point], length: f64) -> Sections {
    let ends = points.iter().skip(1).map(|p| p.at).chain([length]);
    let mut list: Sections = points
        .iter()
        .zip(ends)
        .filter(|(p, end)| *end > p.at)
        .map(|(p, end)| (p.at + EARLY, p.beat, end + EARLY))
        .collect();
    let mut parts: Vec<(f64, f64)> = list.iter().map(|s| (s.1, s.2 - s.0)).collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = parts.iter().map(|p| p.1).sum::<f64>() / 2.0;
    let mut passed = 0.0;
    let usual = parts
        .iter()
        .find(|p| {
            passed += p.1;
            passed >= half
        })
        .map_or(0.5, |p| p.0);
    for s in &mut list {
        for k in [0.5, 2.0] {
            if (s.1 * k / usual - 1.0).abs() < 0.08 {
                s.1 *= k;
            }
        }
    }
    list
}

/// Numbers the beats, also across gaps, and drops those that come much too soon.
fn number(times: &[f64], stumbles: &[bool]) -> Vec<Beat> {
    let steps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    let mut beats: Vec<Beat> = vec![];
    for (i, (&at, &stumble)) in times.iter().zip(stumbles).enumerate() {
        let mut around = steps[i.saturating_sub(8)..(i + 8).min(steps.len())].to_vec();
        around.sort_by(f64::total_cmp);
        let usual = around.get(around.len() / 2).copied().unwrap_or(0.5);
        match beats.last() {
            None => beats.push(Beat { at, index: 0, stumble }),
            Some(last) if at - last.at > 0.6 * usual => {
                let index = last.index + ((at - last.at) / usual).round().max(1.0) as i64;
                beats.push(Beat { at, index, stumble });
            }
            _ => {}
        }
    }
    beats
}

/// One tempo for the whole recording, if at least half of the beats fit. Parts that do not fit are errors of the
/// tool, because the beat goes on in phase after them.
fn steady(beats: &[Beat], sections: &Sections, attacks: &Attacks, length: f64) -> Option<Timing> {
    // Mean of all beats as angles within one beat: how well they agree, and the phase in seconds.
    let wheel = |beat: f64| {
        let (sin, cos) = beats.iter().fold((0.0, 0.0), |(s, c), b| {
            let turn = TAU * b.at / beat;
            (s + turn.sin(), c + turn.cos())
        });
        (f64::hypot(sin, cos) / beats.len() as f64, sin.atan2(cos).rem_euclid(TAU) / TAU * beat)
    };
    let mut steps: Vec<f64> =
        beats.windows(2).map(|w| (w[1].at - w[0].at) / (w[1].index - w[0].index) as f64).collect();
    steps.sort_by(f64::total_cmp);
    let usual = 60.0 / steps[steps.len() / 2];
    let score = |bpm: &f64| wheel(60.0 / bpm).0;
    let search = |middle: f64, width: f64, n: i32| {
        (-n..=n)
            .map(|i| middle + width * i as f64 / n as f64)
            .max_by(|a, b| score(a).total_cmp(&score(b)))
            .unwrap_or(middle)
    };
    let mut bpm = search(search(usual, usual * 0.02, 800), usual * 0.0002, 50);
    // Music software defaults to whole numbers.
    if (bpm - bpm.round()).abs() < 0.05 && score(&bpm.round()) > score(&bpm) - 0.01 {
        bpm = bpm.round();
    }
    let beat = 60.0 / bpm;
    let phase = attacks.nudge(wheel(beat).1, beat);
    let off = |at: f64| ((at - phase + beat / 2.0).rem_euclid(beat) - beat / 2.0).abs();
    let good = beats.iter().filter(|b| off(b.at) < CLOSE).count();
    // Over 24 beats in another tempo is a real change. When the tool loses the beat, its sections are short.
    let own_tempo = sections
        .iter()
        .filter(|s| s.2 - s.0 > 24.0 * s.1 && (s.1 / beat - 1.0).abs() > 0.03)
        .map(|s| s.2 - s.0)
        .sum::<f64>();
    if good * 2 < beats.len() || own_tempo > length * 0.2 {
        return None;
    }
    let bar = bar_start(sections, |t| ((t - phase) / beat).round() as i64) as f64;
    let first = (phase + bar * beat).rem_euclid(4.0 * beat);
    let lost = beats.iter().filter(|b| off(b.at) > beat / 8.0).map(|b| b.at).collect();
    Some(Timing { tempo: TempoMap::constant(bpm, first), unsure: stretches(lost, length) })
}

/// Which of four beats starts the bar. Every section votes for its first beat, weighted by its length.
fn bar_start(sections: &Sections, index: impl Fn(f64) -> i64) -> i64 {
    let mut votes = [0.0; 4];
    for (from, beat, to) in sections.iter().filter(|s| (s.2 - s.0) / s.1 >= STUMBLE) {
        votes[index(*from).rem_euclid(4) as usize] += (to - from) / beat;
    }
    (0..4).max_by(|&a, &b| votes[a as usize].total_cmp(&votes[b as usize]).then(b.cmp(&a))).unwrap_or(0)
}

/// Joins beats that are near each other to (start, end).
fn stretches(beats: Vec<f64>, length: f64) -> Vec<(f64, f64)> {
    let mut found: Vec<(f64, f64)> = vec![];
    for at in beats {
        match found.last_mut() {
            Some(last) if at - last.1 < NOTABLE => last.1 = at,
            _ => found.push((at, at)),
        }
    }
    found.retain(|s| s.1 - s.0 >= NOTABLE);
    found.iter_mut().for_each(|s| s.1 = s.1.min(length));
    found
}

/// Fits the beats with straight lines, each as long as `CLOSE` allows. Returns the corners as (index, seconds).
fn straighten(beats: &[Beat]) -> Vec<(i64, f64)> {
    let point = |i: usize| (beats[i].index, beats[i].at);
    let mut corners = vec![point(0)];
    let mut from = 0;
    while from + 1 < beats.len() {
        let start = corners[corners.len() - 1];
        // Range of slopes that are within `CLOSE` of every beat so far.
        let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
        let mut to = from + 1;
        for (i, b) in beats.iter().enumerate().skip(from + 1) {
            let n = (b.index - start.0) as f64;
            (low, high) = (low.max((b.at - CLOSE - start.1) / n), high.min((b.at + CLOSE - start.1) / n));
            if low > high {
                break;
            }
            to = i;
        }
        // Least squares through the start, so that the corner does not depend on the last beat alone.
        let n = |b: &Beat| (b.index - start.0) as f64;
        let passed = &beats[from + 1..=to];
        let slope = passed.iter().map(|b| n(b) * (b.at - start.1)).sum::<f64>()
            / passed.iter().map(|b| n(b).powi(2)).sum::<f64>();
        let end = beats[to].index;
        corners.push((end, start.1 + (end - start.0) as f64 * slope));
        from = to;
    }
    corners
}

fn tempo_map(corners: &[(i64, f64)], bar: i64) -> Option<TempoMap> {
    let (first, start) = *corners.first()?;
    let bpm = |w: &[(i64, f64)]| 60.0 * (w[1].0 - w[0].0) as f64 / (w[1].1 - w[0].1);
    let mut speeds: Vec<(i64, f64)> = corners.windows(2).map(|w| (w[0].0, bpm(w))).collect();
    let beat = 60.0 / speeds.first()?.1;
    // There may be no beats at the start, so extend the first tempo back.
    let zero = ((first as f64 - start / beat - 1e-6 - bar as f64) / 4.0).ceil() as i64 * 4 + bar;
    // Bars can only start before the first corner or at it.
    let zero = if zero > first { zero - 4 } else { zero };
    let offset = start - (first - zero) as f64 * beat;
    speeds[0].0 = zero;
    speeds.dedup_by(|b, a| (b.1 / a.1 - 1.0).abs() < 1e-4);
    let changes = speeds
        .into_iter()
        .map(|(at, bpm)| Some(TempoChange { tick: Tick::try_from((at - zero) * PPQ as i64).ok()?, bpm }))
        .collect::<Option<Vec<_>>>()?;
    let map = TempoMap { offset, changes };
    map.validate().is_ok().then_some(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{band, clicks};

    fn points(list: &[(f64, f64)]) -> Vec<Point> {
        list.iter().map(|&(at, bpm)| Point { at: at - EARLY, beat: 60.0 / bpm }).collect()
    }

    #[test]
    fn points_are_read_from_a_beatmap() {
        let osu = "osu file format v14\r\n\r\n[General]\r\nMode: 0\r\n\r\n[TimingPoints]\r\n195,521.7391304347826,4,2,-1,100,1,0\r\n300,-50,4,2,-1,100,0,0\r\n16355,500,4,2,-1,100,1,0\r\n\r\n[HitObjects]\r\n1,2,3,4,1,0\r\n";
        let found = read_points(osu);
        assert_eq!(found.len(), 2);
        assert!((60.0 / found[0].beat - 115.0).abs() < 1e-9 && found[1] == Point { at: 16.355, beat: 0.5 });
        assert!(read_points("nothing").is_empty());
    }

    #[test]
    fn a_steady_song_gets_one_tempo_in_spite_of_stumbles() {
        // Rounded to 10 ms, one odd beat, one part in half time, and lost for ten seconds.
        let clip = band(128.0, 0.4);
        let beat = 60.0 / 128.0;
        let at = |n: f64| ((0.4 + n * beat) * 100.0).round() / 100.0;
        let given = points(&[
            (at(4.0), 128.2),
            (at(20.0), 110.0),
            (at(21.0), 127.8),
            (at(48.0), 64.0),
            (at(64.0), 128.0),
            (at(80.0) + 0.17, 150.0),
            (at(86.0) + 0.1, 101.0),
            (at(93.0) + 0.2, 140.0),
            (at(104.0), 128.0),
        ]);
        let t = tidy(&given, &clip).unwrap();
        assert_eq!((t.tempo.changes.len(), t.tempo.changes[0].bpm), (1, 128.0));
        assert!((t.tempo.offset - 0.4).abs() < 0.008, "{t:?}");
        assert_eq!(t.unsure.len(), 1);
        assert!((t.unsure[0].0 - at(80.0)).abs() < 2.0 && (t.unsure[0].1 - at(104.0)).abs() < 2.0, "{t:?}");
    }

    #[test]
    fn a_changing_tempo_is_followed() {
        // Twenty seconds at 100 BPM, then 130.
        let (a, b) = (clicks(100.0, 0.5, 20.2), clicks(130.0, 0.0, 30.0));
        let mut clip = a;
        let change = 0.5 + 32.0 * 0.6;
        clip.frames.truncate((change * clip.rate as f64).round() as usize);
        clip.frames.extend(b.frames);
        let t = tidy(&points(&[(0.51, 99.96), (change - 0.005, 130.05)]), &clip).unwrap();
        for n in 0..32 {
            assert!((t.tempo.seconds(n * PPQ) - 0.5 - n as f64 * 0.6).abs() < 0.012, "beat {n}: {t:?}");
        }
        for n in 0..60 {
            assert!(
                (t.tempo.seconds((32 + n) * PPQ) - change - n as f64 * 60.0 / 130.0).abs() < 0.015,
                "beat {n} after the change: {t:?}"
            );
        }
    }

    #[test]
    fn too_little_is_no_answer() {
        assert_eq!(tidy(&[], &band(120.0, 0.0)), None);
        assert_eq!(tidy(&points(&[(68.0, 120.0)]), &band(120.0, 0.0)), None);
    }
}
