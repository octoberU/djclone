# Song format

A song is a folder:

```text
songs/my-mix/
  song.json      facts, tempo, and which files to use
  easy.json      one chart per difficulty; any of the four may be left out
  hard.json
  green.wav      audio stems: WAV, MP3, FLAC or OGG Vorbis
  red.wav
  blue.wav
  backing.wav
```

The folder name is the song's id. Scores are stored per id and chart contents, so changing a chart starts a new scoreboard.

Songs can be anywhere below `songs/`, up to six folders deep, or in zip files with one or more song folders. If a folder and a zip have the same id, the folder wins. Export in the editor writes such a zip with FLAC audio.

To check all songs:

```powershell
cargo run --release -p djc-tools -- check
```

It validates the files and runs every chart through the bot, which has to reach a perfect score.

## song.json

```json
{
  "version": 1,
  "title": "",
  "tracks": [
    { "title": "Night Bus", "artist": "Someone", "source": "https://...", "license": "..." },
    { "title": "Paper Lanterns", "artist": "Someone Else", "source": "", "license": "" }
  ],
  "charter": "Your name",
  "genre": "House",
  "tempo": { "offset": 0.0, "changes": [{ "tick": 0, "bpm": 122.0 }] },
  "audio": { "green": "green.wav", "red": "red.wav", "blue": "blue.wav", "backing": "backing.wav" },
  "gain": 1.0,
  "preview": 23.6,
  "length": 113.2,
  "charts": { "hard": { "file": "hard.json", "level": 6 } }
}
```

| Field | Meaning |
| --- | --- |
| `title` | Shown in lists. Leave it empty to get "first vs second". |
| `tracks` | One or two credited recordings. Shown when the song starts and in Credits. |
| `tempo.offset` | Where tick 0 is in the audio, in seconds. |
| `tempo.changes` | The first must be at tick 0. Tempo stays constant between changes. |
| `audio` | Any stem may be left out. All start together at time 0. |
| `gain` | Volume of the whole song, 0 to 4. |
| `preview`, `length` | In seconds. |
| `level` | Difficulty shown in the list, 1 to 10. |

A stem is silenced while its lane is missed or faded out. The backing always plays.

## Charts

Time is in ticks: 480 to a quarter note, so 120 is a sixteenth.

```json
{
  "version": 1,
  "notes": [
    { "tick": 0, "lane": "green", "type": "tap" },
    { "tick": 480, "lane": "blue", "type": "hold", "len": 960 },
    { "tick": 1920, "lane": "blue", "type": "scratch", "len": 960, "step": 240, "dir": "any" },
    { "tick": 3840, "lane": "green", "type": "slow_scratch", "len": 960, "dir": "up" },
    { "tick": 4800, "lane": "green", "type": "free_scratch", "len": 960 }
  ],
  "fader": [{ "tick": 5760, "pos": "left" }, { "tick": 7680, "pos": "center" }],
  "spikes": [{ "tick": 8160, "pos": "right" }, { "tick": 8280, "pos": "right" }],
  "euphoria": [{ "tick": 0, "len": 3780 }],
  "effects": [{ "tick": 7680, "len": 7680, "lane": "green", "effect": "beat_roll" }]
}
```

| Part | Meaning |
| --- | --- |
| `tap` | Press on the beat. |
| `hold` | Press and keep the button down for `len`. |
| `scratch` | Green and blue only, as red is a sample. Hold the button and move the platter once every `step`. `dir` is `any`, `up` (away from you) or `down`. |
| `slow_scratch` | Green and blue only. Hold the button and keep the platter moving slowly until the end. `dir` is `up` or `down`. |
| `free_scratch` | Green and blue only. Hold the button and scratch freely for a bonus. |
| `freestyle` | Red only. Every tap within `len` plays the sample at its start again, for a few points. Taps are optional. Put the sample on the red track where the zone begins; the rest of the track is not heard inside. |
| `fader` | From `tick` on, the crossfader belongs at `left`, `center` or `right`. Songs start at center. |
| `spikes` | Quick crossfades, best in rows: at `tick` the crossfader goes over to `pos` and straight back to where `fader` has it. Can be left out. |
| `free_fader` | Where the player moves the crossfader freely for a bonus. `fader` and `spikes` inside are only shown as a suggestion, and from the end on the crossfader is judged again. Both green and blue should play all the way through. Only red notes go with it. Can be left out. |
| `euphoria` | Hit every note inside to earn one bar of euphoria. |
| `effects` | Where turning the effects dial changes the sound and doubles points. `lane` is what it changes; leave it out for the whole mix. `effect` is one of those below, or `filter` if left out. |

| `effect` | Turning the dial |
| --- | --- |
| `filter` | Left takes the highs away, right the lows. |
| `beat_roll` | Repeats the last beat, and shorter pieces the further it is turned. |
| `beat_roll_advance` | Repeats short pieces, but moves on with the song every beat. |
| `stutter` | Chops the sound into pulses, faster the further it is turned. |
| `delay` | Echoes in time: half a beat to the left, three quarters to the right. |
| `flanger` | A whooshing sweep. |
| `wah` | A narrow band that follows the dial. |
| `ring_mod` | Metallic, like a bell. |
| `robot` | A droning machine voice that climbs with the dial. |
| `bit_reduction` | The crunch of an old computer. |

Rules the game enforces:

- Notes are in time order, and notes in one lane do not overlap.
- Fader changes, spikes, euphoria phrases and effects are in time order. Phrases do not overlap, and a spike is never on the same tick as a fader change.

Rules worth following: on the left only green sounds and on the right only blue, with red always open. Do not put notes in a silent lane.
