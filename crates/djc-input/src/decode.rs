//! Turns the state of an XInput turntable into events. PS3 reports are converted to the same [`RawPad`] first.

use crate::{Button, Event, Kind, Source};
use djc_core::FaderPos;
use serde::{Deserialize, Serialize};

/// Turntable state in common units after device-specific mapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawPad {
    pub packet: u32,
    pub buttons: u16,
    /// Left stick X or Y. Platter speed, often as low as 1, so there is no dead zone.
    pub platter: i16,
    /// Right stick X.
    pub effects: i16,
    /// Right stick Y: negative is left.
    pub fader: i16,
}

const BUTTONS: [(u16, Button); 10] = [
    (0x1000, Button::Green),
    (0x2000, Button::Red),
    (0x4000, Button::Blue),
    (0x8000, Button::Euphoria),
    (0x0010, Button::Start),
    (0x0020, Button::Select),
    (0x0001, Button::Up),
    (0x0002, Button::Down),
    (0x0004, Button::Left),
    (0x0008, Button::Right),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Calibration {
    pub invert_platter: bool,
    pub invert_fader: bool,
    /// Raw fader readings at the left stop, middle and right stop.
    pub fader_low: i32,
    pub fader_center: i32,
    pub fader_high: i32,
}

impl Default for Calibration {
    fn default() -> Self {
        Self { invert_platter: false, invert_fader: false, fader_low: -32768, fader_center: 0, fader_high: 32767 }
    }
}

impl Calibration {
    pub fn is_valid(&self) -> bool {
        self.fader_low < self.fader_center && self.fader_center < self.fader_high
    }

    /// For a deck with the platter turned around, which puts the buttons on the right. The platter then turns the
    /// other way, and left on the fader is the blue side.
    pub fn flipped(&self, flipped: bool) -> Self {
        Self {
            invert_platter: self.invert_platter ^ flipped,
            invert_fader: self.invert_fader ^ flipped,
            ..self.clone()
        }
    }

    /// Raw reading to -1..1.
    pub fn fader(&self, raw: i16) -> f32 {
        let c = if self.is_valid() { self.clone() } else { Self::default() };
        let d = raw as i32 - c.fader_center;
        let span = if d < 0 { c.fader_center - c.fader_low } else { c.fader_high - c.fader_center };
        let v = (d as f32 / span as f32).clamp(-1.0, 1.0);
        if self.invert_fader { -v } else { v }
    }
}

/// Seconds between events while the platter turns at a steady speed.
const PLATTER_REPEAT: f64 = 0.004;

pub struct Decoder {
    source: Source,
    last: Option<RawPad>,
    zone: FaderPos,
    fader: f32,
    platter_time: f64,
}

impl Decoder {
    pub fn new(source: Source) -> Self {
        Self { source, last: None, zone: FaderPos::Center, fader: 0.0, platter_time: 0.0 }
    }

    pub fn zone(&self) -> FaderPos {
        self.zone
    }
    pub fn raw(&self) -> Option<RawPad> {
        self.last
    }

    /// Three positions with hysteresis, so a fader near an edge does not flicker.
    fn classify(&self, f: f32) -> FaderPos {
        if f > 0.68 {
            FaderPos::Right
        } else if f < -0.68 {
            FaderPos::Left
        } else if f.abs() < 0.50 {
            FaderPos::Center
        } else {
            self.zone
        }
    }

    /// Emits what changed since the last reading.
    pub fn sample(&mut self, raw: RawPad, time: f64, cal: &Calibration, mut emit: impl FnMut(Event)) {
        let source = self.source;
        let mut send = |kind| emit(Event { time, source, kind });
        let first = self.last.is_none();
        // Buttons held while plugging in are not presses.
        let prev = self.last.unwrap_or(RawPad { platter: 0, ..raw });
        let changed = prev.buttons ^ raw.buttons;
        for (mask, button) in BUTTONS {
            if changed & mask != 0 {
                send(Kind::Button { button, down: raw.buttons & mask != 0 });
            }
        }
        let fader = cal.fader(raw.fader);
        let zone = self.classify(fader);
        if first || zone != self.zone || (fader - self.fader).abs() > 0.002 {
            let delta = if first { 0.0 } else { fader - self.fader };
            (self.zone, self.fader) = (zone, fader);
            send(Kind::Fader { position: fader, delta, zone });
        }
        if first || prev.effects != raw.effects {
            send(Kind::Effects(raw.effects as f32 / 32768.0));
        }
        if raw.platter != prev.platter || (raw.platter != 0 && time - self.platter_time >= PLATTER_REPEAT) {
            // `dt` is how long the previous speed lasted.
            let dt = if prev.platter == 0 { 0.0 } else { (time - self.platter_time).clamp(0.0, 0.05) as f32 };
            self.platter_time = time;
            let sign = if cal.invert_platter { -1 } else { 1 };
            send(Kind::Platter { raw: raw.platter as i32 * sign, dt });
        }
        self.last = Some(raw);
    }

    /// Releases everything that is held.
    pub fn disconnect(&mut self, time: f64, mut emit: impl FnMut(Event)) {
        let Some(last) = self.last.take() else { return };
        let source = self.source;
        for (mask, button) in BUTTONS {
            if last.buttons & mask != 0 {
                emit(Event { time, source, kind: Kind::Button { button, down: false } });
            }
        }
        if last.platter != 0 {
            emit(Event { time, source, kind: Kind::Platter { raw: 0, dt: 0.0 } });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(d: &mut Decoder, raw: RawPad, t: f64) -> Vec<Kind> {
        let mut out = vec![];
        d.sample(raw, t, &Calibration::default(), |e| out.push(e.kind));
        out
    }
    fn pad(buttons: u16, platter: i16, fader: f32) -> RawPad {
        RawPad { buttons, platter, fader: (fader * 32767.0) as i16, ..Default::default() }
    }
    fn decoder() -> Decoder {
        let mut d = Decoder::new(Source::Pad(0));
        run(&mut d, RawPad::default(), 0.0);
        d
    }

    /// Recorded from a real deck, with the expected lanes, direction and fader zone in the last columns.
    #[test]
    fn replays_the_recorded_traces() {
        let csv = include_str!("../tests/data/santroller-replay.csv");
        let (mut moving, mut presses, mut rows) = (0, vec![], 0);
        let mut current = String::new();
        let mut d = decoder();
        for (i, line) in csv.lines().skip(1).enumerate() {
            let c: Vec<&str> = line.split(',').collect();
            if c[0] != current {
                current = c[0].into();
                d = decoder();
            }
            let raw = RawPad {
                buttons: u16::from_str_radix(c[2].trim_start_matches("0x"), 16).unwrap(),
                platter: c[5].parse().unwrap_or(0),
                fader: (c[7].parse::<f32>().unwrap_or(0.0) * 32768.0).clamp(-32768.0, 32767.0) as i16,
                ..Default::default()
            };
            let events = run(&mut d, raw, i as f64 * 0.008);
            assert_eq!((raw.buttons >> 12) & 7, c[8].parse::<u16>().unwrap(), "{line}");
            if let Ok(dir) = c[9].parse::<i32>() {
                assert_eq!((raw.platter as i32).signum(), dir, "{line}");
                if dir != 0 {
                    moving += 1;
                    assert!(
                        events.iter().any(|e| matches!(e, Kind::Platter { raw, .. } if raw.signum() == dir)),
                        "motion lost: {line}"
                    );
                }
            }
            if let Ok(zone) = c[10].parse::<i32>() {
                assert_eq!(
                    d.zone(),
                    [FaderPos::Left, FaderPos::Center, FaderPos::Right][(zone + 1) as usize],
                    "{line}"
                );
            }
            if c[0] == "cal" {
                presses.extend(events.iter().filter_map(|e| {
                    if let Kind::Button { button, down: true } = e { Some((*button, d.zone())) } else { None }
                }));
            }
            rows += 1;
        }
        assert_eq!((rows, moving), (320, 189));
        assert_eq!(
            presses,
            vec![
                (Button::Green, FaderPos::Left),
                (Button::Green, FaderPos::Left),
                (Button::Blue, FaderPos::Right),
                (Button::Blue, FaderPos::Right)
            ]
        );
    }

    #[test]
    fn chords_release_independently() {
        let mut d = decoder();
        run(&mut d, pad(0x5000, 0, 0.0), 0.1);
        assert_eq!(run(&mut d, pad(0x4000, 0, 0.0), 0.2), vec![Kind::Button { button: Button::Green, down: false }]);
    }

    #[test]
    fn fader_hysteresis_matches_the_spec() {
        let mut d = decoder();
        let zones: Vec<_> = [0.0, 0.70, 0.61, 0.49, -0.70]
            .iter()
            .enumerate()
            .map(|(i, &f)| {
                run(&mut d, pad(0, 0, f), i as f64);
                d.zone()
            })
            .collect();
        assert_eq!(zones, [FaderPos::Center, FaderPos::Right, FaderPos::Right, FaderPos::Center, FaderPos::Left]);
    }

    #[test]
    fn every_platter_value_survives_and_sustained_motion_repeats() {
        let mut d = decoder();
        for v in i16::MIN..=i16::MAX {
            let e = run(&mut d, pad(0, v, 0.0), 1.0 + (v as f64 + 32768.0) * 1e-3);
            if v != 0 {
                assert!(e.iter().any(|k| matches!(k, Kind::Platter { raw, .. } if *raw == v as i32)), "{v}");
            }
        }
        let mut d = decoder();
        // 100 ms at speed 3, polled every millisecond: the integral is about 0.3.
        let total: f32 = (0..=100)
            .flat_map(|i| run(&mut d, pad(0, 3, 0.0), 1.0 + i as f64 * 0.001))
            .map(|k| if let Kind::Platter { raw, dt } = k { raw as f32 * dt } else { 0.0 })
            .sum();
        assert!((total - 0.3).abs() < 0.02, "{total}");
    }

    #[test]
    fn plugging_in_is_not_a_press_and_unplugging_releases() {
        let mut d = Decoder::new(Source::Pad(1));
        assert!(!run(&mut d, pad(0x1000, 0, 0.0), 0.0).iter().any(|k| matches!(k, Kind::Button { .. })));
        run(&mut d, pad(0x3000, 5, 0.0), 0.1);
        let mut out = vec![];
        d.disconnect(0.2, |e| out.push(e.kind));
        assert!(out.contains(&Kind::Button { button: Button::Green, down: false }));
        assert!(out.contains(&Kind::Button { button: Button::Red, down: false }));
        assert!(out.contains(&Kind::Platter { raw: 0, dt: 0.0 }));
    }

    #[test]
    fn a_flipped_deck_is_a_mirror_image() {
        let read = |cal: Calibration| {
            let mut out = vec![];
            Decoder::new(Source::Pad(0)).sample(pad(0x1000, 5, -1.0), 0.0, &cal, |e| out.push(e.kind));
            out
        };
        let turned = read(Calibration::default().flipped(true));
        assert!(turned.iter().any(|k| matches!(k, Kind::Platter { raw: -5, .. })));
        assert!(turned.iter().any(|k| matches!(k, Kind::Fader { zone: FaderPos::Right, .. })));
        // A deck that is wired the wrong way round stays corrected.
        let odd = Calibration { invert_fader: true, invert_platter: true, ..Default::default() };
        assert_eq!(odd.flipped(true), Calibration::default());
        assert_eq!(odd.flipped(false), odd);
    }

    #[test]
    fn calibration_handles_offsets_and_nonsense() {
        let c = Calibration { fader_low: -20_000, fader_center: 2_000, fader_high: 30_000, ..Default::default() };
        assert_eq!((c.fader(-20_000), c.fader(2_000), c.fader(30_000)), (-1.0, 0.0, 1.0));
        let bad = Calibration { fader_low: 5, fader_center: 5, fader_high: 5, ..Default::default() };
        assert_eq!(bad.fader(-32768), -1.0);
    }
}
