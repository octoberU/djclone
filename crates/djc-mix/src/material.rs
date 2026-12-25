//! Loads the songs and stems and fits them to the tempo of the mix. Stretching takes seconds and runs in the
//! background. Until it is done, the version at hand is played faster or slower.

use crate::{RATE, Want};
use djc_analysis::{Waveform, loudness_gain};
use djc_audio::{Clip, respeed, stretch};
use djc_edit::mix::Sound;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Delay before stretching starts, so that typing a tempo does not start one job per digit.
const SETTLED: Duration = Duration::from_millis(400);
/// Number of stretched sounds cached per project. Two songs in stems need eight.
const KEEP: usize = 24;

#[derive(Clone)]
pub struct Material {
    pub clip: Arc<Clip>,
    pub wave: Arc<Waveform>,
    /// Pairs of (recording, `clip`) seconds, linear in between.
    pub knots: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State<'a> {
    /// Not playable yet.
    Loading,
    /// Playable, but not at its final quality.
    Fitting,
    Ready,
    Failed(&'a str),
}

struct Work {
    want: Want,
    result: Receiver<anyhow::Result<Material>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

#[derive(Default)]
struct Slot {
    want: Option<Want>,
    since: Option<Instant>,
    made: Option<(Want, Material)>,
    work: Option<Work>,
    failed: Option<String>,
}

pub struct Materials {
    /// Folder for stretched sounds.
    cache: PathBuf,
    slots: HashMap<Sound, Slot>,
}

impl Materials {
    pub fn new(cache: PathBuf) -> Self {
        Self { cache, slots: HashMap::new() }
    }

    /// Starts and collects background work. Returns whether something became playable or failed.
    pub fn update(&mut self, wants: &[Want]) -> bool {
        self.slots.retain(|sound, _| wants.iter().any(|w| w.sound == *sound));
        let mut changed = false;
        for want in wants {
            let slot = self.slots.entry(want.sound).or_default();
            if slot.want.as_ref() != Some(want) {
                // No delay the first time.
                slot.since = slot.want.as_ref().map(|_| Instant::now());
                slot.want = Some(want.clone());
                slot.failed = None;
            }
            changed |= slot.poll();
            slot.start(&self.cache);
        }
        changed
    }

    pub fn get(&self, sound: Sound) -> Option<&Material> {
        self.slots.get(&sound)?.made.as_ref().map(|m| &m.1)
    }

    pub fn state(&self, sound: Sound) -> State<'_> {
        let Some(slot) = self.slots.get(&sound) else { return State::Loading };
        match (&slot.failed, &slot.made, &slot.want) {
            (Some(why), ..) => State::Failed(why),
            (_, None, _) => State::Loading,
            (_, Some((made, _)), Some(want)) if made.same_sound(want) => State::Ready,
            _ => State::Fitting,
        }
    }

    pub fn ready(&self) -> bool {
        self.slots.keys().all(|s| self.state(*s) == State::Ready)
    }

    pub fn failure(&self) -> Option<&str> {
        self.slots.values().find_map(|s| s.failed.as_deref())
    }

    /// Blocks until everything is ready or something has failed.
    pub fn finish(&mut self, wants: &[Want]) {
        self.update(wants);
        while !self.ready() && self.failure().is_none() {
            std::thread::sleep(Duration::from_millis(5));
            self.update(wants);
        }
    }
}

impl Slot {
    fn poll(&mut self) -> bool {
        let Some(work) = &self.work else { return false };
        match work.result.try_recv() {
            Ok(Ok(material)) => {
                // The raw sound comes first, and the fitted one may still follow.
                let done = material.knots == work.want.fit.knots;
                self.made = Some((
                    Want {
                        fit: djc_edit::mix::Fit { knots: material.knots.clone(), ..work.want.fit.clone() },
                        ..work.want.clone()
                    },
                    material,
                ));
                if done {
                    self.work = None;
                }
                true
            }
            Ok(Err(e)) => {
                // Cancelled work reports an error too, which is ignored.
                if self.want.as_ref().is_some_and(|w| w.same_sound(&work.want)) {
                    self.failed = Some(format!("{e:#}"));
                }
                self.work = None;
                true
            }
            Err(TryRecvError::Disconnected) => {
                self.failed = Some("Fitting this sound to the tempo stopped unexpectedly".into());
                self.work = None;
                true
            }
            Err(TryRecvError::Empty) => false,
        }
    }

    fn start(&mut self, cache: &Path) {
        let Some(want) = &self.want else { return };
        if self.work.as_ref().is_some_and(|w| !w.want.same_sound(want)) {
            self.work = None;
        }
        let made = self.made.as_ref().is_some_and(|(m, _)| m.same_sound(want));
        if made || self.work.is_some() || self.failed.is_some() || self.since.is_some_and(|s| s.elapsed() < SETTLED) {
            return;
        }
        let (tx, result) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        // The raw sound only helps if there is nothing yet, or something from another file.
        let raw_first = self.made.as_ref().is_none_or(|(m, _)| m.file != want.file);
        let (w, s, cache) = (want.clone(), stop.clone(), cache.to_path_buf());
        std::thread::spawn(move || {
            let send = |m: anyhow::Result<Material>| _ = tx.send(m);
            let made = make(&w, &cache, &s, &|raw| {
                if raw_first {
                    send(Ok(raw))
                }
            });
            send(made);
        });
        self.work = Some(Work { want: want.clone(), result, stop });
    }
}

fn material(clip: Clip, knots: Vec<(f64, f64)>) -> Material {
    let wave = Arc::new(Waveform::new(&clip));
    Material { clip: Arc::new(clip), wave, knots }
}

/// Decodes and fits a sound. `meanwhile` gets the unfitted version.
fn make(want: &Want, cache: &Path, stop: &AtomicBool, meanwhile: &dyn Fn(Material)) -> anyhow::Result<Material> {
    let kept = cache.join(format!("{}.clip", want.key()));
    if !want.plain()
        && let Ok(clip) = Clip::restore(&kept)
    {
        // The modification time marks it as recently used, for `tidy`.
        _ = std::fs::File::options().write(true).open(&kept).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return Ok(material(clip, want.fit.knots.clone()));
    }
    let clip = load(want)?;
    let end = want.fit.knots.last().map_or(clip.seconds(), |k| k.0);
    if want.plain() {
        return Ok(material(clip.resampled(RATE), want.fit.knots.clone()));
    }
    anyhow::ensure!(!stop.load(Relaxed), "Cancelled");
    let clip = clip.resampled(RATE);
    let raw = material(clip, vec![(0.0, 0.0), (end, end)]);
    let clip = raw.clip.clone();
    meanwhile(raw);
    let fitted = fit(&clip, want, stop).ok_or_else(|| anyhow::anyhow!("Cancelled"))?;
    drop(clip);
    if let Err(e) = std::fs::create_dir_all(cache).and_then(|()| fitted.store(&kept)) {
        // Not fatal: it is stretched again next time.
        log::warn!("{}: {e}", kept.display());
    }
    tidy(cache);
    Ok(material(fitted, want.fit.knots.clone()))
}

fn fit(clip: &Clip, want: &Want, stop: &AtomicBool) -> Option<Clip> {
    if want.keep_pitch {
        return stretch(clip, &want.fit.knots, want.semitones, RATE, stop);
    }
    let record = respeed(clip, &want.fit.knots, RATE);
    if want.semitones == 0 {
        return Some(record);
    }
    let end = record.seconds();
    stretch(&record, &[(0.0, 0.0), (end, end)], want.semitones, RATE, stop)
}

/// Decodes a file and applies its loudness gain.
fn load(want: &Want) -> anyhow::Result<Clip> {
    let read = |path: &Path| {
        if path.extension().is_some_and(|e| e == "clip") { Ok(Clip::restore(path)?) } else { Clip::load(path) }
    };
    let mut clip = read(&want.file)?;
    let gain = match &want.level {
        None => 1.0,
        Some(file) if *file == want.file => loudness_gain(&clip),
        Some(file) => level_of(file)?,
    };
    clip.frames.iter_mut().flatten().for_each(|v| *v *= gain);
    Ok(clip)
}

/// Loudness gain of a recording, computed once for all of its stems.
fn level_of(file: &Path) -> anyhow::Result<f32> {
    type Key = (PathBuf, u64, Option<SystemTime>);
    static KNOWN: Mutex<Vec<(Key, f32)>> = Mutex::new(vec![]);
    // The path alone is not enough: another song may get the folder of a deleted one.
    let meta = std::fs::metadata(file)?;
    let key = (file.to_path_buf(), meta.len(), meta.modified().ok());
    // The lock is held while decoding, so that the other stems wait for the result.
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, gain)) = known.iter().find(|k| k.0 == key) {
        return Ok(*gain);
    }
    let gain = loudness_gain(&Clip::load(file)?);
    known.push((key, gain));
    Ok(gain)
}

/// Deletes the least recently used sounds from the cache.
fn tidy(cache: &Path) {
    let Ok(files) = std::fs::read_dir(cache) else { return };
    let mut files: Vec<_> = files
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "clip"))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    files.sort();
    let old = files.len().saturating_sub(KEEP);
    for (_, path) in &files[..old] {
        if let Err(e) = std::fs::remove_file(path) {
            log::warn!("{}: {e}", path.display());
        }
    }
}
