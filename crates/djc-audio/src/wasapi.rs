//! WASAPI output, event driven, with the smallest period the driver offers. Reopened when the default device changes.

use crate::engine::{OutputInfo, Publisher, Shared};
use crate::mixer::Mixer;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{PCWSTR, Result};

#[derive(Clone, Copy, PartialEq)]
enum Sample {
    F32,
    I32,
    I16,
}

struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    clock_hz: f64,
    event: HANDLE,
    sample: Sample,
    channels: usize,
    rate: u32,
    buffer: u32,
    period: u32,
    exclusive: bool,
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            _ = self.client.Stop();
            _ = CloseHandle(self.event);
        }
    }
}

fn default_device() -> Result<IMMDevice> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eConsole)
    }
}

fn device_id(d: &IMMDevice) -> Option<String> {
    unsafe {
        let id = d.GetId().ok()?;
        let s = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as _));
        s
    }
}

fn format(rate: u32, sample: Sample) -> WAVEFORMATEXTENSIBLE {
    let (bits, valid, sub) = match sample {
        Sample::F32 => (32, 32, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT),
        Sample::I32 => (32, 24, KSDATAFORMAT_SUBTYPE_PCM),
        Sample::I16 => (16, 16, KSDATAFORMAT_SUBTYPE_PCM),
    };
    let align = 2 * bits / 8;
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: 2,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * align as u32,
            nBlockAlign: align,
            wBitsPerSample: bits,
            cbSize: 22,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: valid },
        dwChannelMask: 3,
        SubFormat: sub,
    }
}

impl Stream {
    fn finish(
        client: IAudioClient,
        sample: Sample,
        channels: usize,
        rate: u32,
        period: u32,
        exclusive: bool,
    ) -> Result<Self> {
        unsafe {
            let event = CreateEventW(None, false, false, PCWSTR::null())?;
            let build = || -> Result<_> {
                client.SetEventHandle(event)?;
                let clock: IAudioClock = client.GetService()?;
                Ok((
                    client.GetService::<IAudioRenderClient>()?,
                    clock.GetFrequency()? as f64,
                    clock,
                    client.GetBufferSize()?,
                ))
            };
            match build() {
                Ok((render, clock_hz, clock, buffer)) => Ok(Self {
                    client,
                    render,
                    clock,
                    clock_hz,
                    event,
                    sample,
                    channels,
                    rate,
                    buffer,
                    period,
                    exclusive,
                }),
                Err(e) => {
                    _ = CloseHandle(event);
                    Err(e)
                }
            }
        }
    }

    fn open_shared(device: &IMMDevice) -> Result<Self> {
        unsafe {
            let client: IAudioClient3 = device.Activate(CLSCTX_ALL, None)?;
            let mix = client.GetMixFormat()?;
            let (rate, channels) = ((*mix).nSamplesPerSec, (*mix).nChannels as usize);
            let result = (|| {
                let (mut default, mut fundamental, mut min, mut max) = (0, 0, 0, 0);
                client.GetSharedModeEnginePeriod(mix, &mut default, &mut fundamental, &mut min, &mut max)?;
                client.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, mix, None)?;
                Ok::<_, windows::core::Error>(min)
            })();
            let done = match result {
                // The shared mix format is always 32-bit float.
                Ok(period) => Self::finish(client.into(), Sample::F32, channels, rate, period, false),
                Err(e) => {
                    log::warn!("small audio buffers unavailable ({e}); using the standard shared period");
                    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                    client
                        .Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, mix, None)
                        .and_then(|_| Self::finish(client, Sample::F32, channels, rate, rate / 100, false))
                }
            };
            CoTaskMemFree(Some(mix as _));
            done
        }
    }

    fn open_exclusive(device: &IMMDevice) -> Result<Self> {
        unsafe {
            let mut last = AUDCLNT_E_UNSUPPORTED_FORMAT.into();
            for (rate, sample) in [48_000, 44_100, 96_000]
                .into_iter()
                .flat_map(|r| [Sample::F32, Sample::I32, Sample::I16].map(|s| (r, s)))
            {
                let mut client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let f = format(rate, sample);
                let wave = &f as *const _ as *const WAVEFORMATEX;
                if client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, wave, None).is_err() {
                    continue;
                }
                let mut min = 0;
                client.GetDevicePeriod(None, Some(&mut min))?;
                // At least 3 ms, in units of 100 ns. Below that most onboard codecs crackle.
                let mut period = min.max(30_000);
                let mut init = client.Initialize(
                    AUDCLNT_SHAREMODE_EXCLUSIVE,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    period,
                    period,
                    wave,
                    None,
                );
                if init.as_ref().is_err_and(|e| e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED) {
                    // As documented for this error: ask for the aligned size and start over with it.
                    period = (1e7 * client.GetBufferSize()? as f64 / rate as f64).round() as i64;
                    client = device.Activate(CLSCTX_ALL, None)?;
                    init = client.Initialize(
                        AUDCLNT_SHAREMODE_EXCLUSIVE,
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                        period,
                        period,
                        wave,
                        None,
                    );
                }
                match init {
                    Ok(()) => {
                        return Self::finish(
                            client,
                            sample,
                            2,
                            rate,
                            (period as f64 * rate as f64 / 1e7).round() as u32,
                            true,
                        );
                    }
                    Err(e) => last = e,
                }
            }
            Err(last)
        }
    }

    /// Converts the block to the device format. SAFETY: `block` must fit into the free part of the buffer.
    unsafe fn write(&self, block: &[[f32; 2]]) -> Result<()> {
        unsafe {
            let p = self.render.GetBuffer(block.len() as u32)?;
            let n = block.len() * self.channels;
            match self.sample {
                Sample::F32 => {
                    let out = std::slice::from_raw_parts_mut(p as *mut f32, n);
                    for (o, s) in out.chunks_exact_mut(self.channels).zip(block) {
                        o.fill(0.0);
                        if let [o] = o {
                            *o = (s[0] + s[1]) * 0.5;
                        } else {
                            o[..2].copy_from_slice(s);
                        }
                    }
                }
                Sample::I32 => {
                    let out = std::slice::from_raw_parts_mut(p as *mut i32, n);
                    out.iter_mut().zip(block.iter().flatten()).for_each(|(o, s)| *o = ((s * 8_388_607.0) as i32) << 8);
                }
                Sample::I16 => {
                    let out = std::slice::from_raw_parts_mut(p as *mut i16, n);
                    out.iter_mut().zip(block.iter().flatten()).for_each(|(o, s)| *o = (s * 32_767.0) as i16);
                }
            }
            self.render.ReleaseBuffer(block.len() as u32, 0)
        }
    }

    /// `(host seconds, frames played since the stream began)`
    fn position(&self) -> Result<(f64, f64)> {
        let (mut pos, mut qpc) = (0, 0);
        unsafe { self.clock.GetPosition(&mut pos, Some(&mut qpc))? };
        Ok((qpc as f64 * 1e-7, pos as f64 / self.clock_hz * self.rate as f64))
    }
}

pub(crate) fn run(exclusive: bool, mut mixer: Mixer, shared: Arc<Shared>, ready: SyncSender<u32>) {
    unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
    djc_platform::boost_audio_thread();
    let mut ready = Some(ready);
    // Counts on across reopened streams, so that old anchors stay valid.
    let mut frame = 0u64;
    let mut try_exclusive = exclusive;
    let mut silent = false;
    while !shared.stop.load(Ordering::Relaxed) {
        shared.reopen.store(false, Ordering::Relaxed);
        let opened = default_device().and_then(|d| {
            let stream = match try_exclusive.then(|| Stream::open_exclusive(&d)) {
                Some(Ok(s)) => s,
                Some(Err(e)) => {
                    log::warn!("exclusive audio refused ({e}); using shared mode");
                    try_exclusive = false;
                    Stream::open_shared(&d)?
                }
                None => Stream::open_shared(&d)?,
            };
            Ok((stream, device_id(&d)))
        });
        let (stream, id) = match opened {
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
        mixer.set_rate(stream.rate);
        if let Some(r) = ready.take() {
            _ = r.send(stream.rate);
        }
        let watcher = watch_default_device(id, shared.clone());
        if let Err(e) = play(&stream, &mut mixer, &shared, &mut frame) {
            log::warn!("audio device lost ({e}); reopening");
            std::thread::sleep(Duration::from_millis(100));
        }
        drop(stream);
        watcher.store(true, Ordering::Relaxed);
    }
}

/// Runs the mixer for a second without a device, so that songs and menus go on.
fn run_silent(mixer: &mut Mixer, shared: &Shared, frame: &mut u64) {
    const RATE: u32 = 48_000;
    mixer.set_rate(RATE);
    let (base, start) = (*frame, djc_platform::host_time());
    let timer = djc_platform::PreciseTimer::new();
    let mut publisher = Publisher::new();
    let mut block = [[0f32; 2]; 480];
    while *frame - base < RATE as u64 && !shared.stop.load(Ordering::Relaxed) {
        publisher.anchor(mixer.render(&mut block, *frame));
        *frame += block.len() as u64;
        let now = djc_platform::host_time();
        let played = (now - start) * RATE as f64;
        publisher.flush(shared, now, base as f64 + played, RATE as f64);
        timer.sleep(((*frame - base) as f64 - played) / RATE as f64);
    }
}

/// Polls the default device on another thread, because the query is slow.
fn watch_default_device(current: Option<String>, shared: Arc<Shared>) -> Arc<std::sync::atomic::AtomicBool> {
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = done.clone();
    std::thread::spawn(move || {
        unsafe { _ = CoInitializeEx(None, COINIT_MULTITHREADED) };
        while !flag.load(Ordering::Relaxed) && !shared.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(750));
            if let Some(id) = default_device().ok().and_then(|d| device_id(&d))
                && Some(&id) != current.as_ref()
                && !flag.load(Ordering::Relaxed)
            {
                shared.reopen.store(true, Ordering::Relaxed);
                return;
            }
        }
    });
    done
}

fn play(stream: &Stream, mixer: &mut Mixer, shared: &Shared, frame: &mut u64) -> Result<()> {
    let base = *frame;
    let rate = stream.rate as f64;
    let mut block = vec![[0f32; 2]; stream.buffer as usize];
    let mut publisher = Publisher::new();
    let describe = |queued: u32, underruns| OutputInfo {
        description: format!("WASAPI {}", if stream.exclusive { "exclusive" } else { "shared" }),
        rate: stream.rate,
        period_ms: stream.period as f64 * 1000.0 / rate,
        queued_ms: queued as f64 * 1000.0 / rate,
        underruns,
    };
    // Shared mode queues two periods, and one more after every underrun.
    let mut target = if stream.exclusive { stream.buffer } else { (stream.period * 2).min(stream.buffer) };
    let mut underruns = 0;
    let mut fill = |count: u32, frame: &mut u64, publisher: &mut Publisher| -> Result<()> {
        let b = &mut block[..count as usize];
        publisher.anchor(mixer.render(b, *frame));
        unsafe { stream.write(b)? };
        *frame += count as u64;
        Ok(())
    };
    fill(target, frame, &mut publisher)?;
    unsafe { stream.client.Start()? };
    *shared.info.lock().unwrap() = describe(target, 0);
    while !shared.stop.load(Ordering::Relaxed) && !shared.reopen.load(Ordering::Relaxed) {
        if unsafe { WaitForSingleObject(stream.event, 1000) } != WAIT_OBJECT_0 {
            return Err(AUDCLNT_E_DEVICE_INVALIDATED.into());
        }
        if stream.exclusive {
            fill(stream.buffer, frame, &mut publisher)?;
        } else {
            let padding = unsafe { stream.client.GetCurrentPadding()? };
            if padding == 0 && *frame > base + target as u64 {
                underruns += 1;
                target = (target + stream.period).min(stream.buffer);
                if let Ok(mut i) = shared.info.try_lock() {
                    *i = describe(target, underruns);
                }
            }
            if padding < target {
                fill(target - padding, frame, &mut publisher)?;
            }
        }
        let (host, played) = stream.position()?;
        publisher.flush(shared, host, base as f64 + played, rate);
    }
    Ok(())
}
