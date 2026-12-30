//! ALSA output. PipeWire and PulseAudio are reached through it too, as its `default` device, and they follow the
//! default output of the desktop on their own.

use crate::engine::{OutputInfo, Publisher, Shared};
use crate::mixer::Mixer;
use crate::null::run_silent;
use alsa::pcm::{Access, Format, Frames, HwParams, PCM, State, TstampType};
use alsa::{Direction, Result, ValueOr};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

/// Seconds without progress, after which the device counts as lost.
const PATIENCE: f64 = 1.0;

struct Stream {
    pcm: PCM,
    format: Format,
    rate: u32,
    buffer: usize,
    period: usize,
    exclusive: bool,
    /// The default card at that time. Only looked up for exclusive mode.
    card: Option<String>,
}

impl Stream {
    fn open(device: &str, formats: &[(u32, Format)], period_us: u32, exclusive: bool) -> Result<Self> {
        let mut last = alsa::Error::unsupported("snd_pcm_hw_params");
        let pcm = PCM::new(device, Direction::Playback, false)?;
        for &(rate, format) in formats {
            match Self::setup(&pcm, rate, format, period_us) {
                Ok((rate, period, buffer)) => {
                    return Ok(Self { pcm, format, rate, buffer, period, exclusive, card: None });
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Returns rate, period and buffer as the device has them.
    fn setup(pcm: &PCM, rate: u32, format: Format, period_us: u32) -> Result<(u32, usize, usize)> {
        let hw = HwParams::any(pcm)?;
        hw.set_access(Access::RWInterleaved)?;
        hw.set_format(format)?;
        hw.set_channels(2)?;
        hw.set_rate(rate, ValueOr::Nearest)?;
        let period = hw.set_period_time_near(period_us, ValueOr::Nearest)?;
        // Room for more periods, if two turn out to be too few.
        hw.set_buffer_time_near(period.saturating_mul(8), ValueOr::Nearest)?;
        pcm.hw_params(&hw)?;
        let (rate, period, buffer) = (hw.get_rate()?, hw.get_period_size()?, hw.get_buffer_size()?);
        let sw = pcm.sw_params_current()?;
        // Started by hand.
        sw.set_start_threshold(Frames::MAX)?;
        // PipeWire works in steps of this size.
        sw.set_avail_min(period)?;
        sw.set_tstamp_mode(true)?;
        sw.set_tstamp_type(TstampType::Monotonic)?;
        pcm.sw_params(&sw)?;
        Ok((rate, period as usize, buffer as usize))
    }

    fn open_shared() -> Result<Self> {
        Self::open("default", &[(48_000, Format::FloatLE), (48_000, Format::S16LE)], 5_000, false)
    }

    /// Directly on the sound card. Refused while another program plays something, or a sound server keeps it open.
    fn open_exclusive(card: &str) -> Result<Self> {
        let formats: Vec<_> = [48_000, 44_100, 96_000]
            .into_iter()
            .flat_map(|r| [Format::FloatLE, Format::S32LE, Format::S16LE].map(|f| (r, f)))
            .collect();
        // Below 3 ms most onboard codecs crackle.
        Self::open(card, &formats, 3_000, true)
    }

    /// Converts the block to the device format. It must fit into the free part of the buffer.
    fn write(&self, block: &[[f32; 2]]) -> Result<()> {
        fn all<S: Copy>(out: &[S], write: impl Fn(&[S]) -> Result<usize>) -> Result<()> {
            let mut done = 0;
            while done < out.len() {
                done += write(&out[done..])? * 2;
            }
            Ok(())
        }
        let samples = block.as_flattened();
        match self.format {
            Format::S32LE => {
                let out: Vec<i32> = samples.iter().map(|s| ((s * 8_388_607.0) as i32) << 8).collect();
                all(&out, |o| self.pcm.io_i32()?.writei(o))
            }
            Format::S16LE => {
                let out: Vec<i16> = samples.iter().map(|s| (s * 32_767.0) as i16).collect();
                all(&out, |o| self.pcm.io_i16()?.writei(o))
            }
            _ => all(samples, |o| self.pcm.io_f32()?.writei(o)),
        }
    }

    /// `(host seconds, frames until the next one that is written gets to the speakers)`
    fn position(&self) -> Result<(f64, f64)> {
        let before = djc_platform::host_time();
        let status = self.pcm.status()?;
        let after = djc_platform::host_time();
        let stamp = status.get_htstamp();
        let host = stamp.tv_sec as f64 + stamp.tv_nsec as f64 * 1e-9;
        // Some plugins leave it out, or use the time of day.
        let host = if (before - 0.1..=after).contains(&host) { host } else { (before + after) * 0.5 };
        Ok((host, status.get_delay() as f64))
    }
}

/// The ALSA name of the default output, such as `hw:1,0`. `None` if that is not a sound card, or not known. The sound
/// servers have no library that every system has, but one of these programs is there with either of them.
fn default_card() -> Option<String> {
    let run = |program: &str, args: &[&str]| {
        let out =
            Command::new(program).args(args).env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null()).output();
        out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if let Some(sink) = run("wpctl", &["inspect", "@DEFAULT_AUDIO_SINK@"]) {
        return card(&sink);
    }
    let (name, sinks) = (run("pactl", &["get-default-sink"])?, run("pactl", &["list", "sinks"])?);
    card(sinks.split("\nSink #").find(|s| s.lines().any(|l| l.trim() == format!("Name: {}", name.trim())))?)
}

/// Finds the card and the device in lines such as `alsa.card = "1"`.
fn card(text: &str) -> Option<String> {
    let number = |names: [&str; 2]| {
        let mut lines = text.lines().filter_map(|l| l.trim_start_matches([' ', '\t', '*']).split_once(" = "));
        let found = lines.find(|(name, _)| names.contains(name))?;
        found.1.trim().trim_matches('"').parse::<u32>().ok()
    };
    let (card, device) = (number(["alsa.card", "api.alsa.pcm.card"])?, number(["alsa.device", "api.alsa.pcm.device"])?);
    Some(format!("hw:{card},{device}"))
}

/// Opens the default output. Exclusive mode is not tried on a card that has refused it.
fn open(exclusive: bool, refused: Option<String>) -> Result<Stream> {
    let card = if exclusive { default_card() } else { None };
    let direct = card.as_ref().filter(|c| refused.as_ref() != Some(*c)).and_then(|card| {
        let stream = Stream::open_exclusive(card);
        stream.inspect_err(|e| log::warn!("exclusive audio on {card} refused ({e}); using shared mode")).ok()
    });
    let stream = direct.map_or_else(Stream::open_shared, Ok)?;
    Ok(Stream { card, ..stream })
}

/// On its own thread, because a sound server that is not set up well may never answer.
fn start_to_open(exclusive: bool, refused: Option<String>) -> Receiver<Result<Stream>> {
    let (tx, rx) = sync_channel(1);
    std::thread::spawn(move || tx.send(open(exclusive, refused)));
    rx
}

pub(crate) fn run(exclusive: bool, mut mixer: Mixer, shared: Arc<Shared>, ready: SyncSender<u32>) {
    djc_platform::boost_audio_thread();
    let mut ready = Some(ready);
    // Counts on across reopened streams, so that old anchors stay valid.
    let mut frame = 0u64;
    let (mut silent, mut refused, mut opening) = (false, None, None);
    while !shared.stop.load(Ordering::Relaxed) {
        shared.reopen.store(false, Ordering::Relaxed);
        // An answer that is late already is not waited for again.
        let time = Duration::from_secs(if opening.is_some() { 0 } else { 4 });
        let answer = opening.take().unwrap_or_else(|| start_to_open(exclusive, refused.clone()));
        let opened = match answer.recv_timeout(time) {
            Ok(opened) => opened.map_err(|e| e.to_string()),
            Err(RecvTimeoutError::Timeout) => {
                opening = Some(answer);
                Err("the sound server does not answer".into())
            }
            Err(e) => Err(e.to_string()),
        };
        let stream = match opened {
            Ok(s) => s,
            Err(e) => {
                if !silent {
                    log::error!("no audio output: {e}");
                    silent = true;
                }
                shared.info.lock().unwrap().description = "No audio device".into();
                if let Some(r) = ready.take() {
                    _ = r.send(48_000);
                }
                run_silent(&mut mixer, &shared, &mut frame);
                continue;
            }
        };
        silent = false;
        refused = stream.card.clone().filter(|_| !stream.exclusive);
        mixer.set_rate(stream.rate);
        if let Some(r) = ready.take() {
            _ = r.send(stream.rate);
        }
        let watcher = exclusive.then(|| watch_default_card(stream.card.clone(), shared.clone()));
        if let Err(e) = play(&stream, &mut mixer, &shared, &mut frame) {
            log::warn!("audio device lost ({e}); reopening");
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Some(done) = watcher {
            done.store(true, Ordering::Relaxed);
        }
    }
}

/// Only for exclusive mode. Otherwise the sound server takes care of it.
fn watch_default_card(current: Option<String>, shared: Arc<Shared>) -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) && !shared.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(2000));
            if default_card() != current && !flag.load(Ordering::Relaxed) {
                shared.reopen.store(true, Ordering::Relaxed);
                return;
            }
        }
    });
    done
}

fn play(stream: &Stream, mixer: &mut Mixer, shared: &Shared, frame: &mut u64) -> Result<()> {
    let base = *frame as f64;
    let rate = stream.rate as f64;
    let pcm = &stream.pcm;
    let mut block = vec![[0f32; 2]; stream.buffer];
    let mut publisher = Publisher::new();
    let describe = |queued: usize, underruns| OutputInfo {
        description: format!("ALSA {}", if stream.exclusive { "exclusive" } else { "shared" }),
        rate: stream.rate,
        period_ms: stream.period as f64 * 1000.0 / rate,
        queued_ms: queued as f64 * 1000.0 / rate,
        underruns,
    };
    // Two periods are queued, and one more after every underrun.
    let mut target = (stream.period * 2).min(stream.buffer);
    let mut underruns = 0;
    let mut fill = |count: usize, frame: &mut u64, publisher: &mut Publisher| -> Result<()> {
        let b = &mut block[..count];
        publisher.anchor(mixer.render(b, *frame));
        stream.write(b)?;
        *frame += count as u64;
        Ok(())
    };
    fill(target, frame, &mut publisher)?;
    pcm.start()?;
    *shared.info.lock().unwrap() = describe(target, 0);
    // A timer instead of the device wakes this thread: with a large buffer that is only filled a little, the device
    // would always be ready for more, and a small one would leave no room after an underrun.
    let timer = djc_platform::PreciseTimer::new();
    let mut last = (djc_platform::host_time(), base);
    while !shared.stop.load(Ordering::Relaxed) && !shared.reopen.load(Ordering::Relaxed) {
        match pcm.avail() {
            Ok(free) if pcm.state() != State::XRun => {
                let queued = stream.buffer.saturating_sub(free.max(0) as usize);
                if queued + stream.period / 4 <= target {
                    fill(target - queued, frame, &mut publisher)?;
                }
            }
            // Everything that was queued has been played, or the computer was asleep.
            other => {
                pcm.try_recover(other.err().unwrap_or(alsa::Error::new("underrun", libc::EPIPE)), true)?;
                underruns += 1;
                target = (target + stream.period).min(stream.buffer);
                fill(target, frame, &mut publisher)?;
                if pcm.state() != State::Running {
                    pcm.start()?;
                }
                if let Ok(mut i) = shared.info.try_lock() {
                    *i = describe(target, underruns);
                }
            }
        }
        let (host, waiting) = stream.position()?;
        let played = (*frame as f64 - waiting).max(base);
        publisher.flush(shared, host, played, rate);
        if played > last.1 {
            last = (host, played);
        } else if host - last.0 > PATIENCE {
            return Err(alsa::Error::new("no progress", libc::ETIMEDOUT));
        }
        timer.sleep(stream.period as f64 / rate / 3.0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::card;

    #[test]
    fn the_default_card_is_read_from_either_sound_server() {
        let pipewire = "id 50, type PipeWire:Interface:Node\n    alsa.card = \"1\"\n  * api.alsa.path = \"hw:1,3\"\n\
                        \x20   api.alsa.pcm.device = \"3\"\n";
        assert_eq!(card(pipewire).unwrap(), "hw:1,3");
        let pulse = "\tProperties:\n\t\talsa.card = \"0\"\n\t\talsa.card_name = \"HDA\"\n\t\talsa.device = \"0\"\n";
        assert_eq!(card(pulse).unwrap(), "hw:0,0");
        assert_eq!(card("    api.bluez5.address = \"00:00\"\n"), None);
    }
}
