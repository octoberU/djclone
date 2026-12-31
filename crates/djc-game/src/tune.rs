//! Menu music: a long mix that plays from its start, then loops a part of itself.

use crate::settings::Settings;
use crate::street::Street;
use anyhow::Context;
use djc_audio::{AudioEngine, Clip, Music, Pack};
use djc_platform::host_time;
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

/// Level relative to a song.
const GAIN: f32 = 0.56;
/// Level during big sounds, and the seconds it takes to return.
const DIP: f32 = 0.42;
const RETURN: f32 = 0.7;

/// Written by `tools/menu_sounds.py` beside a mix.
#[derive(Deserialize)]
struct Info {
    /// Jumps from the second time back to the first. Seconds.
    r#loop: (f64, f64),
    /// The first beat that begins a bar.
    bar: usize,
    beats: Vec<f64>,
}

struct Mix {
    music: Arc<Music>,
    bar: usize,
    beats: Vec<f64>,
}

impl Mix {
    /// `name` without its extension.
    fn load(pack: &Pack, name: &str, rate: u32) -> anyhow::Result<Self> {
        let file =
            |kind: &str| pack.get(&format!("{name}.{kind}")).with_context(|| format!("{name}.{kind} is missing"));
        let info: Info = serde_json::from_slice(file("json")?)?;
        let clip = Arc::new(Clip::decode(file("ogg")?.to_vec(), "ogg")?.resampled(rate));
        let (from, to) = info.r#loop;
        anyhow::ensure!(0.0 <= from && from + 1.0 < to && to <= clip.seconds(), "the loop is not inside the music");
        anyhow::ensure!(info.beats.len() > 1 && info.beats.is_sorted(), "the beats are not in order");
        Ok(Self {
            music: Arc::new(Music {
                stems: std::array::from_fn(|i| (i == Tune::LANE).then(|| clip.clone())),
                gain: GAIN,
                live: None,
                around: Some((from, to)),
            }),
            bar: info.bar,
            beats: info.beats,
        })
    }

    /// Beats since the first bar, at a time in the music.
    fn beat(&self, t: f64) -> f64 {
        let i = self.beats.partition_point(|&b| b <= t).clamp(1, self.beats.len() - 1);
        let (a, b) = (self.beats[i - 1], self.beats[i]);
        (i - 1) as f64 + (t - a) / (b - a).max(1e-3) - self.bar as f64
    }
}

#[derive(Default)]
pub struct Tune {
    coming: Option<Receiver<anyhow::Result<Mix>>>,
    mix: Option<Mix>,
    /// The audio engine's number for it when it last started.
    id: Option<u32>,
    /// Position when it was last heard, in seconds.
    at: f64,
    dip: f32,
}

impl Tune {
    /// It plays as this lane, because only lanes can be scratched.
    pub const LANE: usize = 0;

    /// Loads one of the mixes in the background, chosen by the system time.
    pub fn load(root: &Path, rate: u32) -> Self {
        let file = root.join(Pack::FILE);
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as usize / 7);
        let coming = file.is_file().then(|| {
            let load = move || {
                let pack = Pack::load(&file)?;
                let names: Vec<_> =
                    pack.names().filter(|n| n.starts_with("music/")).filter_map(|n| n.strip_suffix(".ogg")).collect();
                anyhow::ensure!(!names.is_empty(), "there is none in the sound pack");
                Mix::load(&pack, names[seed % names.len()], rate)
            };
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || _ = tx.send(load()));
            rx
        });
        Self { coming, ..Default::default() }
    }

    /// Blocks until it is loaded, for films.
    pub fn ready(&mut self) {
        self.mix = self.coming.take().and_then(|rx| rx.recv().ok()?.ok());
    }

    /// Lowers it for a big sound.
    pub fn dip(&mut self) {
        self.dip = 1.0;
    }

    /// Starts, stops and resumes it. Other music has priority.
    pub fn follow(&mut self, audio: &mut AudioEngine, street: &mut Street, settings: &Settings, quiet: bool, dt: f32) {
        if let Some(found) = self.coming.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.coming = None;
            self.mix = found.inspect_err(|e| log::warn!("the menu music cannot be played: {e:#}")).ok();
        }
        let Some(mix) = &self.mix else { return };
        let mine = self.id.is_some() && audio.current() == self.id;
        if mine {
            let now = audio.clock().at(host_time());
            if audio.clock().running() {
                self.at = now.max(0.0);
                street.hear(mix.beat(now - settings.audio_offset as f64 / 1000.0));
            }
            if quiet {
                audio.stop(0.6);
            }
        } else if !quiet && audio.current().is_none() {
            // Fade in when resuming, not from the beginning.
            let fade = if self.at == 0.0 { 0.0 } else { 0.9 };
            audio.play(mix.music.clone(), self.at, fade);
            audio.effect(None);
            self.id = audio.current();
        }
        if self.dip > 0.0 {
            self.dip = (self.dip - dt / RETURN).max(0.0);
            // Slow at first, so the end of the big sound stays clear.
            let level = if mine { 1.0 - (1.0 - DIP) * self.dip.sqrt() } else { 1.0 };
            audio.volumes(settings.master, settings.music * level, settings.sfx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::street::Street;
    use djc_audio::Backend;

    #[test]
    fn the_mixes_of_the_game_can_be_played() {
        let pack = Pack::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(Pack::FILE)).unwrap();
        for name in ["music/menu-1", "music/menu-2"] {
            let began = std::time::Instant::now();
            let mix = Mix::load(&pack, name, 48_000).unwrap();
            println!("{name}: {:.2} s to load", began.elapsed().as_secs_f32());
            // The jump back lands on the same place in a bar, and sounds the same.
            let (from, to) = mix.music.around.unwrap();
            let bars = (mix.beat(to) - mix.beat(from)) / 4.0;
            assert!((bars - bars.round()).abs() < 0.01, "{name}: {bars} bars");
            let clip = mix.music.stems[Tune::LANE].as_ref().unwrap();
            let at = |t: f64| &clip.frames[(t * 48_000.0).round() as usize..][..2400];
            let off = at(from).iter().zip(at(to)).map(|(a, b)| (a[0] - b[0]).abs()).sum::<f32>() / 2400.0;
            let loud = at(from).iter().map(|a| a[0].abs()).sum::<f32>() / 2400.0;
            assert!(off < loud * 0.25, "{name}: {off} of {loud}");
        }
    }

    #[test]
    fn it_gives_way_and_carries_on() {
        let clip = Arc::new(Clip { rate: 48_000, frames: vec![[0.1; 2]; 48_000 * 4] });
        let music =
            Arc::new(Music { stems: [None, None, None, Some(clip)], gain: 1.0, live: None, around: Some((1.0, 3.0)) });
        let mix = Mix { music: music.clone(), bar: 2, beats: (0..8).map(|i| i as f64 * 0.5).collect() };
        assert!((mix.beat(1.25) - 0.5).abs() < 1e-9);
        assert!((mix.beat(-0.5) + 3.0).abs() < 1e-9, "before the first beat it counts back");
        let mut tune = Tune { mix: Some(mix), ..Default::default() };
        let (mut audio, mut street, settings) =
            (AudioEngine::new(Backend::Silent), Street::default(), Settings::default());
        let mut follow = |tune: &mut Tune, audio: &mut AudioEngine, quiet| {
            audio.update();
            tune.follow(audio, &mut street, &settings, quiet, 0.01);
        };
        follow(&mut tune, &mut audio, true);
        assert_eq!(audio.current(), None);
        follow(&mut tune, &mut audio, false);
        let first = audio.current();
        assert!(first.is_some());
        // A song preview takes over, and is left alone.
        audio.play(music.clone(), 0.0, 0.0);
        let other = audio.current();
        follow(&mut tune, &mut audio, false);
        follow(&mut tune, &mut audio, true);
        assert_eq!(audio.current(), other);
        audio.stop(0.0);
        follow(&mut tune, &mut audio, false);
        assert!(audio.current().is_some() && audio.current() != other && audio.current() != first);
        follow(&mut tune, &mut audio, true);
        assert_eq!(audio.current(), None);
    }
}
