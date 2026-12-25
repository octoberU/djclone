"""Builds sounds/music and sounds/sfx from the recordings in import/menu-sounds.

    python tools/menu_sounds.py [sounds] [music]
    cargo run -p djc-tools -- sounds

The second command packs them for the game. Neither the recordings nor the results may be shared as audio files.

Needs numpy, scipy and ffmpeg.
"""

import json
import subprocess
import sys
from pathlib import Path

import numpy as np
from scipy import ndimage, signal

ROOT = Path(__file__).resolve().parent.parent
SOURCES = ROOT / "import/menu-sounds"
R = 48000
rng = np.random.default_rng(7)


def load(name, start=0.0, end=None):
    cmd = ["ffmpeg", "-v", "error", "-i", str(SOURCES / f"{name}.mp3"), "-f", "f32le", "-ac", "2", "-ar", str(R), "-"]
    raw = subprocess.run(cmd, capture_output=True, check=True).stdout
    a = np.frombuffer(raw, np.float32).reshape(-1, 2).astype(np.float64)
    return a[int(start * R): None if end is None else int(end * R)].copy()


def save(path, a, *codec):
    cmd = ["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ac", "2", "-ar", str(R), "-i", "-", *codec, str(path)]
    subprocess.run(cmd, input=a.astype(np.float32).tobytes(), check=True)


def db(v):
    return 10 ** (v / 20)


def fit(a, n):
    return np.vstack([a, np.zeros((n - len(a), 2))]) if len(a) < n else a[:n]


def silence(seconds):
    return np.zeros((int(seconds * R), 2))


def add(to, what, at=0.0, gain=0.0):
    """Mixes `what` into `to` at a time in seconds, extending it if needed."""
    i = int(at * R)
    n = max(len(to), i + len(what))
    out = fit(to, n)
    out[i:i + len(what)] += what * db(gain)
    return out


# Filters are linear phase so transients stay in place.
def eq(a, *points, taps=2047):
    """`points` are (Hz, dB), interpolated over log frequency."""
    f = np.array([1.0] + [p[0] for p in points] + [R / 2])
    g = np.array([points[0][1]] + [p[1] for p in points] + [points[-1][1]], float)
    grid = np.linspace(0, R / 2, 4097)
    want = db(np.interp(np.log(np.maximum(grid, 1.0)), np.log(f), g))
    h = signal.firwin2(taps, grid, want, fs=R)
    return signal.fftconvolve(a, h[:, None], mode="same")


def low_pass(a, f, steep=2):
    return eq(a, (f * 0.7, 0), (f, -3), (f * 2, -12 * steep), (f * 4, -30 * steep))


def high_pass(a, f, steep=2):
    return eq(a, (f / 4, -30 * steep), (f / 2, -12 * steep), (f, -3), (f * 1.4, 0), taps=4095)


def swept(a, freqs, kind="low"):
    """Filter with a moving cutoff, overlap-add with a fixed cutoff per block."""
    n, hop = len(a), 512
    out = np.zeros_like(a)
    win = np.hanning(hop * 2 + 1)[:-1][:, None]
    pad = np.vstack([np.zeros((hop, 2)), a, np.zeros((hop * 2, 2))])
    for i in range(0, n + hop, hop):
        f = np.interp(i / n, np.linspace(0, 1, len(freqs)), freqs)
        spectrum = np.fft.rfft(pad[i:i + hop * 2] * win, 4096, axis=0)
        grid = np.fft.rfftfreq(4096, 1 / R)[:, None]
        ratio = grid / f if kind == "low" else f / np.maximum(grid, 1.0)
        block = np.fft.irfft(spectrum / np.sqrt(1 + ratio ** 6), 4096, axis=0)[:hop * 2]
        lo, hi = max(i - hop, 0), min(i + hop, n)
        out[lo:hi] += block[lo - (i - hop):hi - (i - hop)]
    return out


def read(a, places):
    """Resamples at fractional sample positions."""
    fine = signal.resample_poly(a, 2, 1, axis=0)
    return np.stack([ndimage.map_coordinates(fine[:, c], [places * 2], order=3, mode="constant") for c in (0, 1)], 1)


def pitch(a, semitones):
    """Pitch shift by resampling, so the length changes too."""
    k = 2 ** (semitones / 12)
    if k > 1:
        a = low_pass(a, R / 2 / k * 0.95, 1)
    return read(a, np.arange(int(len(a) / k)) * k)


def fade(a, into=0.002, out=0.02):
    a = a.copy()
    i, o = max(int(into * R), 1), max(int(out * R), 1)
    a[:i] *= np.linspace(0, 1, min(i, len(a)))[:, None]
    a[-o:] *= (np.cos(np.linspace(0, np.pi, min(o, len(a)))) * 0.5 + 0.5)[:, None]
    return a


def warm(a, drive):
    k = db(drive)
    return np.tanh(a * k) / np.tanh(k)


def mono(a):
    return np.repeat(a.mean(1, keepdims=True), 2, 1)


def sweep_tone(seconds, start, end, bend, decay):
    t = np.arange(int(seconds * R)) / R
    f = end + (start - end) * np.exp(-t * bend)
    v = np.sin(2 * np.pi * np.cumsum(f) / R) * np.exp(-t * decay)
    return fade(np.stack([v, v], 1), 0.001, 0.03)


def loudest(a):
    return a / np.abs(a).max()


def swell(seconds, peak, up, down):
    """Rises until `peak`, faster and faster, and falls away."""
    t = np.arange(int(seconds * R)) / R - peak
    return np.where(t < 0, np.exp(t / up), np.exp(-np.maximum(t, 0) / down)) * np.minimum((t + peak) / 0.02, 1)


def air(shape, *freqs, floor=180):
    noise = high_pass(rng.standard_normal((len(shape), 2)), floor, 1)
    return loudest(swept(noise * shape[:, None], freqs))


def alley():
    """Impulse response of the alley: early reflections, then a diffuse tail."""
    n = int(0.75 * R)
    t = np.arange(n) / R
    out = np.zeros((n, 2))
    # ms, gain, pan
    early = [
        (11, .50, -.6), (17, .42, .7), (23, .36, .2), (31, .33, -.8),
        (41, .27, .5), (53, .22, -.3), (67, .19, .8), (83, .14, -.7),
    ]
    for ms, g, side in early:
        out[int(ms * R / 1000)] += np.array([1 - max(side, 0), 1 + min(side, 0)]) * g
    late = rng.standard_normal((n, 2)) * np.exp(-t * 9.5)[:, None] * np.minimum(t / 0.03, 1)[:, None]
    # Highs decay faster.
    late = 0.055 * (low_pass(late, 5200, 1) * np.exp(-t * 7)[:, None] + low_pass(late, 1900, 1))
    out = high_pass(low_pass(out, 6500, 1) + late, 260, 1)
    return out / np.sqrt((out ** 2).sum(0).mean())


ALLEY = alley()


def room(a, wet):
    """Alley reverb. `wet` in dB relative to the dry sound."""
    a = np.vstack([a, silence(0.75)])
    answer = [signal.fftconvolve(a[:, c] * 0.75 + a[:, 1 - c] * 0.25, ALLEY[:, c])[:len(a)] for c in (0, 1)]
    a = a + np.stack(answer, 1) * db(wet)
    # Trim the inaudible end.
    loud = np.abs(a).max(1)
    end = np.nonzero(loud > loud.max() * 0.004)[0][-1]
    return fade(a[:end], 0.0005, 0.03)


# K-weighting, ITU-R BS.1770, coefficients for 48 kHz.
def weighted(a):
    b1, a1 = [1.53512485958697, -2.69169618940638, 1.19839281085285], [1.0, -1.69065929318241, 0.73248077421585]
    b2, a2 = [1.0, -2.0, 1.0], [1.0, -1.99004745483398, 0.99007225036621]
    return signal.lfilter(b2, a2, signal.lfilter(b1, a1, a, axis=0), axis=0)


def blocks(a, seconds):
    p = (weighted(a) ** 2).sum(1)
    n = max(int(seconds * R), 1)
    if len(p) < n:
        p = np.pad(p, (0, n - len(p)))
    c = np.concatenate([[0], np.cumsum(p)])
    return (c[n:] - c[:-n])[::max(n // 4, 1)] / n


def lufs(a):
    p = blocks(a, 0.4)
    p = p[p > 10 ** ((-70 + 0.691) / 10)]
    p = p[p > p.mean() * 0.1]
    return -0.691 + 10 * np.log10(p.mean())


def punchiness(a):
    """Loudest 50 ms, in LUFS."""
    return -0.691 + 10 * np.log10(blocks(a, 0.05).max())


def limit(a, ceiling):
    """True peak limiter, 3 ms lookahead, 100 ms release."""
    top = db(ceiling)
    peaks = np.abs(signal.resample_poly(a, 4, 1, axis=0)).max(1)
    peaks = peaks[:len(a) * 4].reshape(-1, 4).max(1)
    ahead = int(0.003 * R)
    need = np.minimum(1.0, top / np.maximum(peaks, 1e-9))
    need = ndimage.minimum_filter1d(need, ahead * 2 + 1)
    slow = -signal.lfilter([1], [1], -need)
    release = np.exp(-1 / (0.10 * R))
    g, last = np.empty_like(slow), 1.0
    if slow.min() < 1.0:
        for i, v in enumerate(slow):
            last = v if v < last else 1 - (1 - last) * release
            last = min(last, v)
            g[i] = last
    else:
        g[:] = 1.0
    g = ndimage.uniform_filter1d(g, ahead)
    return a * g[:, None]


# `zero`: time of beat 0 in seconds. `beats`: how many are used.
SWAG = dict(file="swag", zero=0.148, bpm=91.0, beats=130)
MAGIC = dict(file="funky-magic", zero=0.021, bpm=120.0, beats=288, turns=1)
HAIRCUT = dict(file="funks-haircut", zero=0.0, bpm=116.0, beats=96, turns=2)
LEVEL = -16.0
BANDS = np.array([60, 120, 250, 500, 1000, 2000, 4000, 8000, 12000], float)


def spectrum(a):
    f, p = signal.welch(a.mean(1), R, nperseg=8192)
    return np.array([10 * np.log10(p[(f >= b / 1.5) & (f < b * 1.5)].mean()) for b in BANDS])


def master_tracks():
    tracks = {t["file"]: load(t["file"]) for t in (SWAG, MAGIC, HAIRCUT)}
    shapes = {k: spectrum(v) for k, v in tracks.items()}
    middle = np.mean([s - s.mean() for s in shapes.values()], 0)
    for name, a in tracks.items():
        # Halfway to the average spectrum of all three.
        off = np.clip((middle - (shapes[name] - shapes[name].mean())) * 0.5, -3.0, 3.0)
        # Leave room for the menu sounds around 2 to 4 kHz.
        off[5:7] -= 1.2
        a = eq(a, (25, -30), (34, -3 + off[0]), *[(b, g) for b, g in zip(BANDS, off)], (17000, off[-1]), taps=8191)
        # Mono bass.
        low = low_pass(a, 110, 1)
        a = a - low + mono(low)
        tracks[name] = a * db(LEVEL - lufs(a))
        print(f"  {name:15} {lufs(load(name)):6.1f} LUFS, EQ {np.round(off, 1)}")
    return tracks


def warp(audio, t, beat):
    """`beat` is the beat of the track to play at each output sample."""
    return read(audio, (t["zero"] + beat * 60 / t["bpm"]) * R)


def echo(a, beat, repeats=6, back=0.56):
    """Dotted eighth echo of the last beat."""
    step = int(beat * 0.75 * R)
    out = np.zeros((step * (repeats + 2), 2))
    tap = high_pass(low_pass(a, 5000, 1), 380, 1)
    for i in range(repeats):
        tap = low_pass(tap, 5000 * 0.82 ** i, 1)[:, ::-1]
        at = step * (i + 1)
        n = min(len(tap), len(out) - at)
        out[at:at + n] += tap[:n] * back ** (i + 1)
    return fade(out, 0.002, 0.2)


def section(tracks, now, following):
    """One track. The last bars ramp to the next tempo, bring in its hats and drop the bass."""
    a, b = tracks[now["file"]], tracks[following["file"]]
    beats = now["beats"] * now["turns"]
    # Tempo ramp over 8 bars, then 4 bars at the next tempo.
    dense = np.linspace(0, beats, beats * 64 + 1)
    bpm, next_bpm = now["bpm"], following["bpm"]
    speed = np.interp(dense, [0, beats - 48, beats - 16, beats], [bpm, bpm, next_bpm, next_bpm])
    when = np.concatenate([[0], np.cumsum(60 / ((speed[1:] + speed[:-1]) / 2) * np.diff(dense))])
    n = int(round(when[-1] * R))
    beat = np.interp(np.arange(n) / R, when, dense)
    if now["turns"] > 1:
        # Seamless loop, so just tile it.
        one = int(round(now["beats"] * 60 / now["bpm"] * R))
        a = np.vstack([a[:one]] * now["turns"] + [a[:R]])
    out = warp(a, now, beat)
    place = lambda k: int(round(np.interp(k, dense, when) * R))
    # Hats of the next track over the last 16 beats.
    start = place(beats - 16)
    hats = high_pass(warp(b, following, beat[start:] - (beats - 16)), 3000, 2)
    k = np.linspace(0, 1, len(hats))[:, None]
    out[start:] += hats * db(-22 + 17 * k)
    # Bass out over the last two bars.
    start = place(beats - 8)
    part = out[start:]
    thin = high_pass(np.vstack([out[start - R:start], part]), 260, 1)[R:]
    k = np.clip(np.linspace(0, 1.25, len(part)), 0, 1)[:, None] ** 1.5
    out[start:] = part * (1 - k) + thin * k
    tail = echo(fade(out[place(beats - 1):], 0.004, 0.02), 60 / following["bpm"]) * db(-7)
    return out, tail, np.interp(np.arange(beats), dense, when)


def opening(tracks):
    """The first track, ending in a platter stop and a scratch."""
    a = tracks["swag"]
    t = SWAG
    n = int(round((t["zero"] + t["beats"] * 60 / t["bpm"]) * R))
    beat = 60 / t["bpm"]
    places = np.arange(n, dtype=float)
    stop = n - int(beat * R)
    k = np.arange(n - stop) / (n - stop)
    places[stop:] = stop + np.cumsum(np.maximum(1 - k * 1.12, 0) ** 0.8)
    out = read(a, places)
    out[stop:] *= (np.clip((1 - k) * 4, 0, 1) ** 0.5)[:, None]
    scratch = load("dj-spin-scratch", 0.22, 2.26)
    scratch = warm(eq(scratch, (120, -12), (300, 0), (2500, 1), (9000, -4)), 3)
    want = int(1.45 * R)
    scratch = fade(scratch[-want:] if len(scratch) > want else scratch, 0.03, 0.012)
    scratch *= db(LEVEL + 3.5 - punchiness(scratch))
    at = n - len(scratch)
    out[at:] *= np.linspace(1, 0.72, len(scratch))[:, None]
    out[at:] += scratch
    beats = [t["zero"] + i * beat for i in range(t["beats"])]
    return fade(out, 0.02, 0.004), beats


def mix(tracks, first, second):
    """Opening, both tracks, then 32 beats of the first again as the loop point."""
    out, beats = opening(tracks)
    # Beat 2 of the opening is the first of a bar.
    down = 2
    parts, tails = [], []
    for now, then in ((first, second), (second, first)):
        parts.append((section(tracks, now, then), now))
    marks = []
    for (audio, tail, times), now in parts:
        at = len(out)
        marks.append(at)
        beats += [at / R + v for v in times]
        out = np.vstack([out, audio])
        tails.append((len(out), tail))
    again = 32
    head, _, times = parts[0][0]
    upto = int(round(times[again] * R))
    beats += [len(out) / R + v for v in times[:again]]
    out = np.vstack([out, head[:upto]])
    for at, tail in tails:
        n = min(len(tail), len(out) - at)
        out[at:at + n] += tail[:n]
    loop = ((marks[0] + upto) / R, len(out) / R)
    # One second of padding after the loop end.
    out = np.vstack([out, head[upto:upto + R]])
    out = limit(out, -1.5)
    return out, loop, beats, down


def make_music():
    print("music")
    tracks = master_tracks()
    where = ROOT / "sounds/music"
    where.mkdir(parents=True, exist_ok=True)
    for name, first, second in (("menu-1", MAGIC, HAIRCUT), ("menu-2", HAIRCUT, MAGIC)):
        out, loop, beats, down = mix(tracks, first, second)
        a, b = (int(round(v * R)) for v in loop)
        seam = np.abs(out[a:a + 4800] - out[b:b + 4800]).max()
        save(where / f"{name}.ogg", out, "-c:a", "libvorbis", "-q:a", "6")
        info = {"loop": [round(v, 6) for v in loop], "bar": down, "beats": [round(v, 4) for v in beats]}
        (where / f"{name}.json").write_text(json.dumps(info), encoding="utf8")
        peak = 20 * np.log10(np.abs(out).max())
        print(f"  {name}: {len(out) / R:.1f} s, loop {loop[0]:.2f} to {loop[1]:.2f}, {lufs(out):.1f} LUFS")
        print(f"    peak {peak:.1f} dB, difference at the loop point {seam:.4f}")


def sounds():
    punch = load("punch", 0.0, 0.5)
    noise = load("record-noise")
    made = {}

    # Moving through a list
    a = high_pass(low_pass(pitch(load("light-switch", 0.535, 0.66), -3), 8500, 1), 240, 1)
    a = fade(a[:int(0.10 * R)], 0.0005, 0.06) / np.abs(a).max()
    a = add(a, sweep_tone(0.05, 420, 190, 90, 85), 0.001, -11)
    made["tick"] = (room(a, -25), -19.5)

    # Poster change. The slap is at 0.165 s, when the poster lands.
    a = pitch(load("page-turn", 0.13, 0.66), 4)
    a = high_pass(low_pass(a, 7500, 1), 420, 1)
    a = fade(a[:int(0.34 * R)], 0.01, 0.12)
    a = swept(a / np.abs(a).max(), [2500, 7000, 5000, 2000]) * db(-5)
    slap = low_pass(pitch(punch, 5), 1500, 1)
    slap = fade(slap[:int(0.14 * R)], 0.0005, 0.10) / np.abs(slap).max()
    made["page"] = (room(add(a, slap, 0.165, -4), -13), -17.0)

    # Spray can
    a = low_pass(load("spray-jet", 0.115, 0.5), 8000, 2)
    a = swept(fade(high_pass(a, 350, 1), 0.001, 0.22), [7500, 5000, 2200])
    a = a / np.abs(a).max() * db(-3)
    click = high_pass(pitch(load("light-switch", 0.535, 0.64), -6), 200, 1)
    a = add(a, fade(click / np.abs(click).max(), 0.0005, 0.03), 0.0, -6)
    a = add(a, sweep_tone(0.16, 170, 73.4, 45, 24), 0.0, -3)
    made["confirm"] = (room(warm(a, 2), -14), -17.0)

    # Marker cap
    a = pitch(load("marker-cap", 0.355, 0.62), -3)
    a = eq(a, (90, -18), (200, 0), (700, 2), (5000, 0), (9000, -10))
    a = fade(a / np.abs(a).max(), 0.0005, 0.08)
    made["back"] = (room(add(a, sweep_tone(0.08, 130, 260, 30, 40), 0.0, -9), -13), -18.0)

    # Paint roller transition, panned with the picture
    a = low_pass(load("spray-can", 0.09, 0.80), 7000, 2)
    a = swept(high_pass(a, 380, 1), [900, 3200, 5200, 2400, 700])
    n = len(a)
    k = np.linspace(0, 1, n)
    a = a / np.abs(a).max() * (np.sin(np.pi * k ** 0.75) ** 0.8)[:, None]
    air = pitch(load("whoosh-light", 0.03, 0.43), -7)
    a = add(a, fade(air / np.abs(air).max(), 0.02, 0.1), 0.05, -3)
    k = np.linspace(0, 1, len(a))
    a = mono(a) * np.stack([np.cos(k * np.pi / 2) * 0.8 + 0.35, np.sin(k * np.pi / 2) * 0.8 + 0.35], 1)
    made["swipe"] = (room(fade(a, 0.01, 0.08), -12), -17.5)

    # Torn paper transition
    a = pitch(load("paper-tear", 0.115, 0.72), -3)
    a = eq(a, (120, -20), (350, 1), (1500, 3), (5000, 0), (9000, -7), (14000, -16))
    a = fade(a / np.abs(a).max(), 0.001, 0.12)
    a = add(a, fade(low_pass(pitch(load("whoosh-light", 0.03, 0.43), -10), 1200, 1), 0.02, 0.1) * 2.5, 0.0, -6)
    made["tear"] = (room(warm(a, 2), -13), -16.0)

    # Leaving the title screen
    a = load("dj-title-call", 0.045, 0.92)
    a = eq(a, (70, -14), (180, 2), (1200, 0), (3500, 1), (8000, -3), (14000, -10))
    made["start"] = (room(warm(fade(a, 0.001, 0.08), 3), -15), -14.0)

    # Starting a song
    a = load("dj-spin-scratch", 0.215, 1.75)
    a = warm(eq(a, (60, -14), (160, 2), (1200, 0), (3500, 1), (8000, -3), (14000, -10)), 3)
    k = np.linspace(0, 1, len(a))
    a = fade(swept(a, [14000, 14000, 9000, 1500]), 0.002, 0.45)
    made["scratch"] = (room(a, -15), -14.0)

    # Needle drop and crackle, no reverb
    a = low_pass(pitch(punch, -7), 420, 1)
    a = fade(a / np.abs(a).max(), 0.001, 0.2)
    tock = low_pass(pitch(load("light-switch", 0.535, 0.62), -9), 2200, 1)
    a = add(a, fade(tock / np.abs(tock).max(), 0.0005, 0.03), 0.004, -8)
    crackle = eq(noise[int(0.6 * R):int(2.7 * R)], (120, -20), (500, 0), (3500, 1), (9000, -5), (14000, -14))
    crackle = crackle / np.sqrt((crackle ** 2).mean()) * 0.045
    crackle *= (np.minimum(np.linspace(0, 40, len(crackle)), 1) * np.linspace(1, 0, len(crackle)) ** 0.7)[:, None]
    made["needle"] = (fade(add(a, crackle, 0.03, 0), 0.0005, 0.2), -16.0)

    # Zoom into the groove
    a = pitch(load("whoosh-heavy", 0.02, 0.95), -2)
    a = mono(a / np.abs(a).max()) * 0.7 + 0.3 * a / np.abs(a).max()
    length = int(1.05 * R)
    a = fit(a, length)
    k = np.linspace(0, 1, length)
    hiss = rng.standard_normal((length, 2)) * (0.16 * k ** 1.6 * (1 - k ** 14))[:, None]
    a = swept(a + hiss, [3000, 5500, 7000, 2600, 260])
    low = sweep_tone(1.05, 92, 30, 2.2, 0.0) * (np.sin(np.pi * k ** 1.5) ** 1.2)[:, None]
    made["dive"] = (fade(warm(add(a, low, 0.0, -4), 2), 0.02, 0.16), -13.5)

    # Logo on the title screen, impact at 0.42 s
    air = pitch(load("whoosh-heavy", 0.02, 0.9), 1)[::-1]
    k = np.linspace(0, 1, int(0.42 * R))
    air = fit(air[-len(k):] if len(air) > len(k) else np.vstack([silence((len(k) - len(air)) / R), air]), len(k))
    air = swept(air / np.abs(air).max() * (k ** 2.2)[:, None], [500, 1500, 6000])
    boom = load("boom", 0.0, 3.4)
    start = np.nonzero(np.abs(boom).max(1) > 0.12 * np.abs(boom).max())[0][0]
    boom = eq(boom[max(start - 48, 0):], (28, -18), (45, 0), (120, 0), (260, -3), (900, 0), (3000, 2), (9000, -4))
    boom = fade(boom[:int(2.7 * R)] / np.abs(boom).max(), 0.0005, 1.8)
    hit = eq(pitch(punch, -2), (120, -4), (400, 0), (2500, 4), (8000, -4))
    boom = add(boom, fade(hit / np.abs(hit).max(), 0.0005, 0.1), 0.0, -5)
    made["boom"] = (room(add(air * db(-7), boom, 0.42, 0), -16), -10.5)

    # Rewind. The game pulls the song back at the same time, this is the hand and the needle.
    a = load("dj-spin-scratch", 0.30, 2.0)
    n = int(0.62 * R)
    u = np.linspace(0, 1, n)
    # Backwards, faster and faster, then caught.
    speed = 0.35 + 2.6 * u ** 1.5 * np.clip((1 - u) / 0.12, 0, 1)
    a = read(a[::-1], np.cumsum(speed))
    a = swept(warm(high_pass(a, 260, 1) / np.abs(a).max(), 5), [1500, 4000, 8500, 9000, 3000])
    air = pitch(load("whoosh-heavy", 0.02, 0.95), 5)[::-1]
    air = fit(high_pass(air, 300, 1)[-n:], n) / np.abs(air).max()
    a = add(a, air * (u ** 1.5)[:, None], 0.0, -3)
    a = fade(a, 0.015, 0.03)
    catch = low_pass(pitch(punch, 2), 2200, 1)
    a = add(a, fade(catch / np.abs(catch).max(), 0.0005, 0.12), 0.60, -5)
    made["rewind"] = (room(a, -16), -14.5)

    # Euphoria begins: a hit, and the air opens up
    hit = eq(boom, (50, -14), (120, -5), (400, 0), (3000, 2), (9000, 0))[:int(1.3 * R)]
    a = fade(hit / np.abs(hit).max(), 0.0005, 1.0)
    a = add(a, sweep_tone(0.7, 190, 41, 14, 9), 0.0, -7)
    air = pitch(load("whoosh-heavy", 0.10, 1.0), 2)
    spray = pitch(load("spray-jet", 0.13, 0.5), 3)
    n = int(1.1 * R)
    k = np.linspace(0, 1, n)
    wide = fit(air / np.abs(air).max(), n) + 0.5 * fit(spray / np.abs(spray).max(), n)
    wide += rng.standard_normal((n, 2)) * 0.10
    wide = swept(wide * ((1 - k) ** 1.3 * np.minimum(k * 25, 1))[:, None], [500, 3500, 9000, 12000, 12000])
    a = add(a * db(-4), high_pass(wide / np.abs(wide).max(), 420, 1), 0.0, 0)
    a = add(a, fade(load("dj-spin-scratch", 0.22, 0.55), 0.005, 0.12) * 1.2, 0.02, -7)
    made["euphoria"] = (room(warm(a, 2), -12), -12.0)

    # Euphoria ends: the same air closes, and the record sinks back
    n = int(0.8 * R)
    k = np.linspace(0, 1, n)
    air = fit(high_pass(load("whoosh-heavy", 0.12, 1.05), 300, 1), n)
    a = air / np.abs(air).max() + rng.standard_normal((n, 2)) * 0.10
    a = swept(a * ((1 - k) ** 1.2 * np.minimum(k * 40, 1))[:, None], [9000, 3200, 1100, 420, 250])
    a = add(a, sweep_tone(0.6, 210, 48, 6, 5), 0.0, -14)
    made["comedown"] = (room(high_pass(fade(a, 0.004, 0.2), 60, 1), -13), -17.5)
    made.update(changes(room, punch, boom))
    return made


def changes(room, punch, boom):
    """The changes of screen. Each draws breath, snaps over when the picture does, and settles."""
    made = {}
    drop = loudest(eq(boom[:int(1.1 * R)], (30, -10), (50, 0), (140, 0), (400, -4), (3000, -6), (9000, -12)))
    knock = loudest(low_pass(pitch(punch, -3), 900, 1))
    rush = loudest(load("whoosh-heavy", 0.02, 0.95))
    light = loudest(load("whoosh-light", 0.03, 0.43))
    back = rush[::-1]

    # A breath pulled in, a deep drop, and water behind it. The wave leaves the middle at 0.27 s.
    at = 0.27
    a = fade(back[-int(at * R):] * (np.linspace(0, 1, int(at * R)) ** 2)[:, None], 0.01, 0.004)
    a = swept(a, [400, 1500, 5000]) * db(-13)
    rise = load("rises", 0.545 - at - 0.01, 0.545)
    a = add(a, loudest(fade(eq(rise, (40, -4), (90, 0), (3000, 2), (12000, 0)), 0.08, 0.006)), 0.0, -3)
    a = add(a, fade(drop, 0.0005, 0.7), at, -2)
    a = add(a, sweep_tone(0.65, 150, 36, 9, 5.5), at, -3)
    wet = air(swell(0.75, 0.05, 0.02, 0.16), 6500, 2600, 1100, 420)
    t = np.arange(len(wet)) / R
    wet = loudest(wet + 0.8 * read(wet, np.maximum(np.arange(len(wet)) - (0.004 + 0.003 * np.sin(2 * np.pi * 3.1 * t)) * R, 0)))
    a = add(a, wet, at, -9)
    made["ripple"] = (room(fade(a, 0.004, 0.2), -12), -14.0)

    # The laser runs backwards while it charges up, and forwards when the light cuts across around 0.29 s.
    n = int(0.95 * R)
    t = np.arange(n) / R
    shape = swell(0.95, 0.29, 0.085, 0.11)
    hum = np.sign(np.sin(2 * np.pi * 110 * t)) * 0.3 + signal.sawtooth(2 * np.pi * np.cumsum(110 * 2 ** np.clip(t / 0.29, 0, 1)) / R)
    hum = swept(np.stack([hum, np.roll(hum, 90)], 1) * shape[:, None], [300, 1500, 7000, 2500, 700, 300])
    a = loudest(hum) * db(-17)
    a = add(a, air(shape, 1500, 9000, 12000, 5000, 1500, floor=700), 0.0, -12)
    laser = loudest(eq(load("laser-sweep", 0.0, 0.62), (40, -12), (110, -6), (300, 0), (2500, 3), (9000, 4)))
    a = add(a, fade(swept(laser[:int(0.27 * R)][::-1], [300, 1200, 9000]), 0.14, 0.004), 0.0, -9)
    a = add(a, fade(swept(laser, [16000, 9000, 3500, 1400]), 0.001, 0.4), 0.27, -4)
    wind = loudest(load("fast-pass", 0.74, 1.45))
    a = add(a, fade(swept(wind * swell(len(wind) / R, 0.27, 0.07, 0.12)[:, None], [800, 5000, 14000, 5000, 1500]), 0.02, 0.1), 0.02, -2)
    a = fit(a, n)
    a = add(a, fade(knock, 0.0005, 0.12), 0.27, -8)
    made["flare"] = (room(fade(a, 0.02, 0.2), -13), -15.5)

    # Panes set in one after another and turn over in a shimmer of chimes. They pass between 0.20 and 0.50 s.
    a = silence(0.95)
    pane = loudest(high_pass(pitch(load("light-switch", 0.535, 0.62), 5), 1200, 1))
    for i in range(9):
        when = 0.05 + 0.055 * i
        side = 0.8 * np.sin(i * 2.4)
        spot = np.array([1 - max(side, 0) * 0.8, 1 + min(side, 0) * 0.8])
        a = add(a, fade(pane, 0.0005, 0.03) * spot, when, -13 + 0.6 * i)
    # Dark and short, so it never sounds like a bell.
    chimes = loudest(high_pass(pitch(load("sparkle", 0.95, 2.0), -3), 700, 1))
    chimes = swept(chimes[:int(0.95 * R)] * swell(0.95, 0.36, 0.11, 0.13)[:, None], [1500, 5000, 8500, 4500, 1800])
    a = add(a, loudest(chimes), 0.0, -2)
    wind = loudest(load("fast-pass", 0.72, 1.55))
    a = add(a, fade(swept(wind * swell(len(wind) / R, 0.31, 0.09, 0.12)[:, None], [900, 4000, 9000, 3000, 900]), 0.02, 0.1), 0.03, -6)
    a = add(a, fade(sweep_tone(0.45, 105, 46, 10, 8), 0.001, 0.2), 0.27, -13)
    made["glass"] = (room(fade(a, 0.01, 0.25), -10), -16.0)

    # A pulsing bass shoots up with the lines, crackles while they hang, and loses its power at 0.57 s.
    n = int(1.0 * R)
    t = np.arange(n) / R
    a = signal.sawtooth(2 * np.pi * 73.4 * t) + 0.6 * signal.sawtooth(2 * np.pi * 73.9 * t)
    shape = np.clip((t - 0.02) / 0.22, 0, 1) ** 2 * np.clip((0.60 - t) / 0.05, 0, 1)
    pulse = 0.30 + 0.70 * (0.5 + 0.5 * np.cos(2 * np.pi * 12.8 * (t - 0.24))) ** 2
    a = loudest(swept(np.stack([a, np.roll(a, 60)], 1) * (shape * pulse)[:, None], [150, 700, 4200, 3400, 1800, 300])) * db(-3)
    crackle = fit(load("glitch", 0.33, 0.93), n)
    crackle = swept(crackle * (shape + 1e-6)[:, None], [500, 2500, 7000, 5000, 2500, 400])
    a = add(a, loudest(high_pass(crackle, 220, 1)), 0.0, -9)
    a = add(a, fade(knock, 0.0005, 0.2), 0.20, -7)
    a = add(a, sweep_tone(0.40, 330, 38, 11, 7), 0.55, -5)
    a = add(a, fade(drop[:int(0.4 * R)], 0.0005, 0.25), 0.57, -5)
    made["ridges"] = (room(warm(fade(a, 0.01, 0.1), 2), -13), -15.0)

    # Three sleeves flap over
    a = silence(0.1)
    page = loudest(high_pass(low_pass(pitch(load("page-turn", 0.13, 0.66), -2), 6500, 1), 200, 1))
    slap = loudest(low_pass(pitch(punch, 2), 1100, 1))
    for i, when in enumerate((0.10, 0.235, 0.37)):
        flap = fade(pitch(page, i * 2 - 1)[:int(0.26 * R)], 0.01, 0.1)
        a = add(a, flap * np.array([1.1 - 0.2 * i, 0.7 + 0.2 * i]), when, -3)
        a = add(a, fade(slap[:int(0.16 * R)], 0.0005, 0.1), when + 0.19, -4 + i)
    made["crates"] = (room(a, -13), -14.5)
    return made


def make_sounds():
    print("sounds                 loudest    peak  length")
    where = ROOT / "sounds/sfx"
    where.mkdir(parents=True, exist_ok=True)
    for name, (a, level) in sounds().items():
        # +3.1 dB makes up for the game playing them at 70 %.
        a = limit(a * db(level + 3.1 - punchiness(a)), -0.6)
        save(where / f"{name}.wav", a, "-c:a", "pcm_s16le")
        print(f"  {name:20} {punchiness(a):6.1f}  {20 * np.log10(np.abs(a).max()):6.1f}  {len(a) / R:5.2f} s")


if __name__ == "__main__":
    what = sys.argv[1:] or ["sounds", "music"]
    if "sounds" in what:
        make_sounds()
    if "music" in what:
        make_music()
