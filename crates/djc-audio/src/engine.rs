use crate::clock::Timeline;
use crate::effect::EffectSetup;
use crate::mixer::{Command, Mixer, Music, STEM_COUNT, Trash};
use crate::{Clip, SongClock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// Together with other programs, with the smallest period the driver allows.
    #[default]
    Shared,
    /// The device alone, for less latency. Other programs lose their sound. Falls back to shared.
    Exclusive,
    /// Real-time timing without a device, for tests and captures.
    Silent,
}

#[derive(Clone, Debug, Default)]
pub struct OutputInfo {
    pub description: String,
    pub rate: u32,
    pub period_ms: f64,
    /// Sound queued ahead of the speakers.
    pub queued_ms: f64,
    pub underruns: u32,
}

pub(crate) struct Shared {
    pub timeline: Mutex<Timeline>,
    pub info: Mutex<OutputInfo>,
    pub stop: AtomicBool,
    pub reopen: AtomicBool,
    /// What the silent device plays, while recording.
    pub tape: Mutex<Option<Vec<[f32; 2]>>>,
}

/// Handle to the audio thread. Commands are applied at the start of the next output block.
pub struct AudioEngine {
    commands: rtrb::Producer<Command>,
    trash: rtrb::Consumer<Trash>,
    shared: Arc<Shared>,
    clock: SongClock,
    next_id: u32,
    current: Option<u32>,
    rate: u32,
    thread: Option<JoinHandle<()>>,
}

impl AudioEngine {
    pub fn new(backend: Backend) -> Self {
        let (commands, command_rx) = rtrb::RingBuffer::new(1024);
        let (trash_tx, trash) = rtrb::RingBuffer::new(1024);
        let shared = Arc::new(Shared {
            timeline: Default::default(),
            info: Default::default(),
            stop: false.into(),
            reopen: false.into(),
            tape: Default::default(),
        });
        let mixer = Mixer::new(48_000, command_rx, trash_tx);
        // Wait for the rate of the device, so that songs can be converted to it while loading.
        let (ready, opened) = std::sync::mpsc::sync_channel(1);
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || match backend {
                Backend::Shared | Backend::Exclusive => {
                    crate::device::run(backend == Backend::Exclusive, mixer, s, ready)
                }
                _ => crate::null::run(mixer, s, ready),
            })
            .expect("could not start the audio thread");
        let rate = opened.recv().unwrap_or(48_000);
        Self {
            commands,
            trash,
            shared,
            clock: SongClock::default(),
            next_id: 0,
            current: None,
            rate,
            thread: Some(thread),
        }
    }

    /// Call once per frame. Updates the clock and frees audio that the mixer is done with.
    pub fn update(&mut self) {
        while self.trash.pop().is_ok() {}
        self.clock.update(&self.shared.timeline.lock().unwrap());
    }

    pub fn clock(&self) -> &SongClock {
        &self.clock
    }
    pub fn info(&self) -> OutputInfo {
        self.shared.info.lock().unwrap().clone()
    }
    /// Starts to record what [`Backend::Silent`] would play.
    pub fn record(&self) {
        *self.shared.tape.lock().unwrap() = Some(vec![]);
    }
    pub fn recorded(&self) -> Vec<[f32; 2]> {
        self.shared.tape.lock().unwrap().take().unwrap_or_default()
    }
    /// Rate of the first device that was opened. Convert clips to it when loading.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn send(&mut self, c: Command) {
        if self.commands.push(c).is_err() {
            log::warn!("audio command dropped: queue is full");
        }
    }

    /// Replaces what was playing. `at` is a song time and may be negative for a lead-in.
    pub fn play(&mut self, music: Arc<Music>, at: f64, fade: f32) {
        self.next_id += 1;
        self.current = Some(self.next_id);
        self.clock.reset(self.next_id, at);
        self.send(Command::Play { id: self.next_id, music, at, fade });
    }
    /// Lets other music follow when this one gets to a time, and fades this one out under it. Until [`Self::turn_over`]
    /// the clock runs on in the time of this one. Anything that plays or stops music calls it off.
    pub fn follow_with(&mut self, music: Arc<Music>, at: f64, fade: f32) {
        self.next_id += 1;
        self.clock.follow(self.next_id, at);
        self.send(Command::Next { id: self.next_id, music, at, fade });
    }
    /// The clock and all commands are about the music that followed from now on.
    pub fn turn_over(&mut self) {
        if let Some(id) = self.clock.turn_over() {
            self.current = Some(id);
        }
    }
    /// Continues at the same position with a changed version of the music.
    pub fn swap(&mut self, music: Arc<Music>) {
        self.send(Command::Swap(music));
    }
    /// Number of the last `play`, unless it was told to stop.
    pub fn current(&self) -> Option<u32> {
        self.current
    }
    /// Slows the music down to a stop, like a hand on the record.
    pub fn brake(&mut self, seconds: f32) {
        self.current = None;
        self.send(Command::Brake { seconds });
    }
    pub fn stop(&mut self, fade: f32) {
        self.current = None;
        self.send(Command::Stop { fade });
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.send(Command::Pause(paused));
    }
    pub fn seek(&mut self, to: f64) {
        self.send(Command::Seek(to));
    }
    pub fn spin_back(&mut self, to: f64, seconds: f64, beat: f64) {
        self.send(Command::SpinBack { to, seconds, beat });
    }
    pub fn stem_gains(&mut self, gains: [f32; STEM_COUNT]) {
        for (stem, gain) in gains.into_iter().enumerate() {
            self.send(Command::StemGain { stem, gain });
        }
    }
    /// Cuts stems exactly in time with the song, as the crossfader does in a chart.
    pub fn cuts(&mut self, cuts: Option<([bool; STEM_COUNT], djc_core::Cuts)>) {
        self.send(Command::Cuts(cuts));
    }
    pub fn scratch(&mut self, stem: usize, speed: Option<f32>) {
        self.send(Command::Scratch { stem, speed });
    }
    /// Between these song times the red lane is silent, and every tap plays it from the start.
    pub fn freestyle(&mut self, zone: Option<(f64, f64)>) {
        self.send(Command::Freestyle(zone));
    }
    /// A tap in the freestyle when the song gets to a time, or now.
    pub fn tap(&mut self, at: Option<f64>) {
        self.send(Command::Tap(at));
    }
    /// Sets the effect for the dial, or removes it.
    pub fn effect(&mut self, setup: Option<EffectSetup>) {
        self.send(Command::Effect(setup));
    }
    pub fn dial(&mut self, amount: f32) {
        self.send(Command::Dial(amount));
    }
    pub fn sfx(&mut self, clip: &Arc<Clip>, gain: f32, pan: f32, pitch: f32) {
        self.send(Command::Sfx { clip: clip.clone(), gain, pan, pitch });
    }
    pub fn volumes(&mut self, master: f32, music: f32, sfx: f32) {
        self.send(Command::Volumes { master, music, sfx });
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

/// Passes timing to the game without blocking the audio thread. If the game holds the lock, the anchors wait here
/// until the next block.
pub(crate) struct Publisher {
    pending: [crate::mixer::Anchor; 16],
    count: usize,
}

impl Publisher {
    pub fn new() -> Self {
        Self { pending: Default::default(), count: 0 }
    }
    pub fn anchor(&mut self, a: Option<crate::mixer::Anchor>) {
        if let Some(a) = a {
            if self.count == self.pending.len() {
                self.pending.rotate_left(1);
                self.count -= 1;
            }
            self.pending[self.count] = a;
            self.count += 1;
        }
    }
    pub fn flush(&mut self, shared: &Shared, host: f64, played: f64, rate: f64) {
        if let Ok(mut t) = shared.timeline.try_lock() {
            t.set_played(host, played, rate);
            for a in &self.pending[..self.count] {
                t.push_anchor(*a);
            }
            self.count = 0;
        }
    }
}
