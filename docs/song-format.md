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

## PS3 disc mixes

Put readable PS3 ISO rips of DJ Hero or DJ Hero 2 beside the executable. Reopen Play to rescan, including after removing a disc. The filename does not matter. With a development build, use the folder that contains djc-game.exe. The check command looks beside djc-tools.exe.

Play lists user songs first, then DJ Hero and DJ Hero 2. Each section is alphabetical. Pause on a disc mix to hear a looping preview of up to 16 seconds from its preview point. Selecting Play starts the full mix from the beginning.

The loader reads the on-disc track list, credits and difficulty charts. It indexes DJ Hero files using Joliet and looks up DJ Hero 2 files inside DISC0.IMG using the [GameArchives FSG format](https://github.com/maxton/GameArchives/blob/master/Library/FSGIMG/FSGIMGPackage.cs). No mounting or full extraction is needed. Each mix has a stable ID based on the game and track number. Duplicate discs only contribute one copy, and local songs with the same ID take priority. Disc mixes stay out of the editor and exports.

On the first preview or play, the game downloads [vgmstream for Windows x64](https://github.com/vgmstream/vgmstream/releases/tag/r2168) from GitHub and checks its SHA-256 before installing it under %LOCALAPPDATA%\DJ Clone\decoders. Later plays work offline. Only the selected audio bank is staged temporarily, and decoded samples go straight to the mixer.

Easy through Expert use the DJ part. Easier charts have the crossfades of Expert and mark the ones the game makes for the player: every one on Easy, quick ones and nearly all spikes on Medium. The loader keeps those out of the chart, and they are only heard. Guitar parts play as backing, and Play gives battle mixes solo rules. Tutorials, calibration and vocals are omitted. The short pieces between the mixes of a megamix are only played in there (`Song::is_bridge`). Difficulty ratings are estimates. Times in the list come from the disc metadata and can differ from the audio duration. Missing freestyle samples leave the original lane audio in place. The reader expects contiguous files and readable disc data. DJ Hero has no spikes of its own: it writes them as two crossfades, over and back in less than a quarter of a beat, and the loader makes spikes of those. The audio of both has a little silence in front that the charts do not count (`Song::disc_padding`).

### Campaigns

Each disc adds its own campaign, with the clubs, sets, opponents and star gates on it: `setlisting.xml` in `DJHERO.FAR` for DJ Hero, `EMPIREMODE.XML` for DJ Hero 2. The menu row is only there while a disc is. Sets with a mix that is missing and venues are left out. Stars are kept in `userdata/campaign.json` for each difficulty, apart from the scoreboard. Each difficulty has its own way through a campaign: only stars earned on it or on a harder one open sets there. A battle has to be won to count.

### Power decks

`Campaign::decks` are the power decks of DJ Hero 2, each with the set that gives it (`EMPIREMODE.XML`, and the `DECKS` folder of the archive). What is unlocked follows from the progress and is not saved. DJs, outfits, headphones and ordinary decks are left out until the game can show them. They are in `DJLIST.XML` files.

### Battles

DJ battle mixes come with `CHUNKREMIX.XML`, which says who has which lane when, and where the checkpoints end (`Chart::turns`). Other mixes get a checkpoint every eight bars. The disc also has recordings of people playing every campaign battle, at three strengths for each difficulty. Those are what an opponent plays in the campaign; elsewhere the computer makes its own mistakes.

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
| `spikes` | Quick crossfades, best in rows: at `tick` the crossfader goes over to `pos` and straight back to where `fader` has it. `len` is how many ticks the other side is heard, a moment if it is left out. Can be left out. |
| `free_fader` | Optional spans where the player mixes freely for a bonus. Only red notes go with them. The game detects audible passages independently on the green and blue stems before applying the crossfader. With only a backing track it uses the authored `fader` and `spikes` as suggestions. |
| `mix_green`, `mix_blue` | Optional arrays of `{ "tick": 960, "len": 480 }` spans. Adding any cue in a free section replaces automatic detection for both sides of that section. Overlap across colors is allowed. Keep each color sorted and free of overlaps. Cues are visual only. In Compose, use Freestyle (0) to draw a section and drag inside it on green or blue to set cues. Delete its cues to restore automatic detection. |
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
- Fader changes, spikes, euphoria phrases and effects are in time order. Phrases do not overlap, and a spike is never on the same tick as a fader change, except for one to the middle that begins a row from side to side.

Rules worth following: on the left only green sounds and on the right only blue, with red always open. Do not put notes in a silent lane.
