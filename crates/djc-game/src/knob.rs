//! Sends the current effect zone and the dial's amount to the audio engine.

use djc_audio::{AudioEngine, EffectSetup};
use djc_core::{PPQ, Session, Tick};

#[derive(Default)]
pub struct Knob {
    /// Zone and amount last sent.
    sent: Option<(Option<usize>, f32)>,
}

impl Knob {
    /// Call every frame while the song plays.
    pub fn follow(&mut self, audio: &mut AudioEngine, s: &Session) {
        let zone = s.effect().map(|e| e.0);
        let amount = s.effect().map_or(0.0, |e| e.1);
        if self.sent.is_none_or(|sent| sent.0 != zone) {
            audio.effect(zone.map(|z| setup(s, z)));
            self.sent = Some((zone, 0.0));
        }
        if self.sent.is_some_and(|sent| (sent.1 - amount).abs() > 0.004) {
            audio.dial(amount);
            self.sent = Some((zone, amount));
        }
    }
}

fn setup(s: &Session, zone: usize) -> EffectSetup {
    let (zone, tempo) = (&s.chart.effects[zone], &s.chart.tempo);
    // A zone on one lane affects that stem alone, one on all lanes every stem.
    let stems = std::array::from_fn(|stem| zone.lane.is_none_or(|l| l.index() == stem));
    let tick = tempo.ticks(zone.start).round() as Tick;
    EffectSetup { effect: zone.effect, stems, grid: zone.start, beat: tempo.seconds(tick + PPQ) - tempo.seconds(tick) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::{Chart, Effect, EffectZone, Lane, Note, NoteKind, Rules, Span, TempoMap};

    #[test]
    fn a_zone_keeps_time_with_its_song_and_stays_on_its_lane() {
        let zone = |tick, lane| EffectZone { span: Span { tick, len: PPQ }, lane, effect: Effect::Delay };
        let chart = Chart {
            notes: vec![Note { tick: 0, lane: Lane::Red, kind: NoteKind::Tap }],
            effects: vec![zone(4 * PPQ, Some(Lane::Blue)), zone(8 * PPQ, None)],
            ..Default::default()
        };
        let s = Session::new(chart.compile(&TempoMap::constant(100.0, 0.5)).unwrap().into(), Rules::default());
        let e = setup(&s, 0);
        assert_eq!((e.effect, e.stems), (Effect::Delay, [false, false, true, false]));
        assert!((e.grid - 2.9).abs() < 1e-9 && (e.beat - 0.6).abs() < 1e-9);
        assert_eq!(setup(&s, 1).stems, [true; 4]);
    }
}
