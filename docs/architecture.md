# Architecture

| Crate | Contents | Depends on |
| --- | --- | --- |
| `djc-core` | Charts, tempo, judging, scoring | |
| `djc-platform` | What [every system](#systems) does its own way: clock, file dialog, clipboard, trash, child processes, downloads | |
| `djc-audio` | Output, mixer, effects, scratching, song clock, time stretching, FLAC writer | core, platform |
| `djc-input` | Turntable, keyboard and mouse, on their own threads | core, platform |
| `djc-song` | Song folders and zip files, library, saved scores | core |
| `djc-analysis` | Beat, key, loudness, band splitting, waveforms | core, audio |
| `djc-edit` | Editor document: project file, undo, publishing | core, song |
| `djc-jobs` | Runs the [external tools](external-tools.md) and downloads them | platform, audio, analysis |
| `djc-mix` | Live playback, rendering and export of a mix | core, song, audio, analysis, edit |
| `djc-ui` | Draw list, layout, text, mouse and keyboard focus | |
| `djc-gfx` | wgpu renderer for `djc-ui` canvases, the 3D menu scene, transitions | ui |
| `djc-game` | Window, screens, highway, editor UI | all of the above |
| `djc-tools` | Demo songs, importer, checker, packaging | core, song, audio, analysis |

`assets/` has everything the game loads at runtime. `tools/menu_sounds.py` generates the sounds and the menu music in `sounds/`, and `cargo run -p djc-tools -- sounds` packs them into `assets/sounds.bin`. Only the pack is in the repository, as the license of the recordings does not allow sharing them as audio files. `tools/loading_art.py` generates the picture of the loading screen.

## Systems

Everything that depends on the system is in one of these places. Each has a file or folder per system with the same functions, and the compiler picks one, so nothing else asks where it runs.

| | Windows | Linux |
| --- | --- | --- |
| `djc-platform/src` | `windows/` | `linux/` |
| `djc-audio/src` | `wasapi.rs` | `alsa.rs`, also for PipeWire and PulseAudio |
| `djc-input/src` | `windows/`: XInput, WinUSB for PS3 mode, key states | `linux/`: evdev, hidraw for PS3 mode, X11 key states |
| `djc-jobs/src/system` | `windows.rs`, `tools.json` | `linux.rs`, `tools-linux.json` |
| `djc-game/src` | `shell.rs`: `imp`, `theme.rs`: `files` | the same |

- **Clock:** `djc_platform::host_time` has to be the clock that the audio positions and the input events use. That is `QueryPerformanceCounter` on Windows and `CLOCK_MONOTONIC` on Linux.
- **Controllers:** `Pad` in `djc-input/src/pad.rs` has the units of XInput, and PS3 reports are decoded in `ps3.rs`. A system only has to fill these in.
- **Keyboard on Linux:** X11 is used where it is available, also through XWayland, because it can be asked for the keys 1000 times a second. With Wayland alone, keys arrive with the events of the window.
- **Mouse:** its raw movement turns the platter, without the acceleration of the system. Windows reports it to one window of a program, which is a hidden one in `djc-input/src/windows/mouse.rs`. On Linux it comes from XInput 2, or from the events of the window with Wayland alone.
- **Graphics:** DirectX 12, then Vulkan on Windows. Vulkan on Linux.
- **Fonts:** come from the system, so text looks different on Linux. `assets/fonts/bold.ttf`, `regular.ttf` and `poster.ttf` go first if they exist.

### Building on Linux

Needs a C compiler, `pkg-config` and the headers of ALSA, in Debian and Ubuntu:

```sh
sudo apt install gcc libc6-dev pkg-config libasound2-dev
```

Without a Linux computer, `docs/linux.md` has a container that builds and tests it on Windows.

## Timing

The sound card is the clock. `djc-audio` pairs the playback position with the system clock and smooths the pairs, and `SongClock::at(host_time)` converts any timestamp to song time.

The input thread timestamps every change (1000 Hz polling for controllers and keyboard; PS3 reports arrive at about 100 Hz and are stamped on arrival). The mouse can report more often than that, so `djc-input/src/rub.rs` turns its steps into readings like those of a platter. The hand may rub up and down or sideways: `Lean` notices which, so that the drift of a stroke does not count. Judging uses these timestamps, so frame rate does not affect hits. `cargo run -p djc-input --example monitor` prints the events.

`Renderer::begin` waits for the display before input and clock are read, with at most one frame queued.

`audio_offset` compensates for latency that the system does not report, such as Bluetooth, and shifts judging and picture. `video_offset` shifts only the picture, on top of that. `screens/calibrate.rs` measures both: how late the player presses to a click, and to silent notes drawn without either offset.

## Judging

`Session` takes timestamped `Input`s and `advance(time)` and returns `Event`s. It is deterministic; the bot and the tests drive the same code. All windows and points are in `Rules`, measured from footage of the original game.

- **Crossfader:** may be off by `Rules::fade_window` around a change. After that the streak is lost and the lane is cut until it is back. Notes can only be hit with the crossfader where their lane is (`Session::off_lane`), and a press anywhere else is a stray one. Euphoria plays the crossfader automatically.
- **Spikes:** the crossfader has to arrive on the other side within `Rules::spike_window`, or half the distance to the next move, once for each spike. From side to side in a row it can take up all the time to the next one, and the lanes rest in the middle: the crossfade to there on the tick of the first one is not judged (`CompiledFade::joined`). Coming back late only counts as a wrong crossfader. Crossfades and spikes are heard as written, not when the hand makes them (`Session::on_time`). Only a hand that is wrong or misses them is heard itself. `Session::cuts` tells the mixer in advance, which makes them to the sample. In recordings of DJ Hero 2 they are all within 2 ms of the chart.
- **Automatic crossfades:** easier charts from the discs leave some crossfades to the game (`Chart::auto_fader`). They change what is heard, but the highway and judging stay with `Chart::fader`. Meanwhile the player's crossfader may be anywhere.
- **Scratches:** green and blue only. One stroke per step while the button is held. For an arrow the platter has to turn the right way within `arrow_window` of it; it may have started long before. A step in both directions has `scratch_slack` on both sides. A slow turn reads as motion and rest in turn, so a stroke only ends with a change of direction or a longer rest. A slow scratch is judged the same way, in quarters of a beat, so steady motion fills all of them.
- **Platter:** `djc_input::Hand` smooths the coarse readings, ignores the flicker of a deck at rest and notices when the platter is thrown back for a rewind. `djc-audio/src/scratch.rs` turns its speed into sound: every stroke starts on the last clap or snare of the song, because a held note only slides up and down, and it is softer in quiet parts. The song goes on below it, muffled by every stroke, so a scratch is heard without being loud. What is on red is left out if something else can be scratched, as samples belong to their notes. When the record is let go, the lane gets up to speed and joins the song again. `cargo run -p djc-audio --example scratches` writes scratches of any song to a WAV file.
- **Lanes:** `Session::lane_state` is waiting, playing or cut. The highway only displays it. A cut lane comes back after `Rules::recovery`.
- **Sets:** the songs of a campaign set go on without a break (`Next` in `screens/play.rs`). The next one starts at its time 0 on the beat that the one before ends with (`Compiled::out`), which the music on the discs is made for. The mixer gets it in advance (`Command::Next`) and lets the old one fade under it. For `OVERLAP` seconds both are judged, and a press belongs to the song with something to hit there. Each has a score, streak and replay of its own.
- **Effects dial:** the endless encoder is unwrapped to an amount that starts at 0 in every zone. `Rules::dial_hold` is how long turning counts after it stops. The lanes under it bend to the side it is turned to, swell and light up (`Highway::line`).
- **Flipped deck:** `Calibration::flipped` mirrors platter and crossfader on input, `Canvas::mirror` the picture. Nothing in between knows about it.

- **Replays:** `Recorder` sits between the player and the `Session`, `Playback` between a `Replay` and the `Session`. Both advance it through the same code, in slices that end at multiples of 5 ms, so a replay comes to exactly the same score at any frame rate. Inputs are rounded to milliseconds before they are judged. A turning platter is recorded only when it starts, turns around or stops. Whatever a player does must go through the `Recorder`, never straight to the `Session`. Before a replay is shown, `Play::watch` runs it at once and compares the score. The file format is in `djc-song/src/replays.rs`; raise its version when old files can no longer be read.

- **Freestyles:** `NoteKind::Freestyle` on red pays `Rules::freestyle_points` for every tap, as in footage of the original. It is no note to `Stats`, phrases and the streak, so it can be left out. `djc-audio/src/pad.rs` keeps the lane silent inside and plays it from the start of the zone with every tap, so the sample needs no file of its own. The bot's taps are sent ahead (`djc-game/src/pads.rs`) to land on the beat. Sections that touch are drawn as one, each still has its own sample.

- **Free crossfader:** in `Chart::free_fader` the player mixes green and blue as they like. The crossfades and spikes inside are not judged (`CompiledFade::free`); the highway shows them as stripes and the bot follows them, as in footage of the original. Every cut puts `Rules::free_fade_points` in a pot, at most one per sixteenth, and the pot is paid at the end. How the original counts could not be measured, only that it pays at the end, and about as much. `Session::mix` is the crossfader that is heard, also in euphoria, which does not take it over here.

### Battles

`Battle` (`djc-core/src/battle.rs`) holds one `Session` for each player and everything between them. It is as deterministic as a `Session` and knows nothing about devices: `input(who, ..)`, `advance(time)`, and then its `Clash`es and the `Event`s of both.

- **Checkpoints:** whoever hits a higher percentage wins one, and precision breaks a tie. In a checkpoint battle more than half of them is a knockout. A DJ battle goes on to the end.
- **Turns:** in a DJ battle each player gets a chart of their own from `Chart::side`. `Compiled::rests` is where a lane belongs to the other player: nothing is judged there, and the crossfader may be anywhere if both of its lanes rest.
- **Rewind:** there is only one, in star battles. A streak earns it, and a new one of full length takes it from the other player. Using it locks the other player out until the song is back where it was.
- **Freestyles:** a section belongs to whoever is first (`Session::take`).
- **Power decks:** `Rules::powered` (`djc-core/src/power.rs`) changes the rules of one player. Stars are still measured against the best score without a deck. Decks count in power deck battles and in the sets of DJ Hero 2's campaign. A score on the board and its replay remember theirs.
- **Banks:** in streak battles and the accumulator, euphoria banks the streak instead. Each phrase adds a bank to the three at the start.
- **Rival:** the computer plays through the same `input` as a person. It follows a recording from the disc, or misses in small groups until it comes to its percentage.

`screens/duel.rs` plays them. Both hear one song, so a lane is quiet when one of the two active players has dropped it, and out when both have. The record follows the first who scratches, people before the computer, and the effect dial whoever turned it first. In the original only the picture could be measured, so the sound is our own choice.

To add an effect, extend `djc_core::Effect` and `Rack::run` in `djc-audio/src/effect.rs`.

## Rendering

A `Canvas` is one ordered list of shapes, for text, UI and the highway alike. `canvas.wgsl` evaluates them as distance fields, so there is no MSAA.

Screens use 1920 x 1200 units. 16:10 to 16:9 is filled by stretching slightly; other ratios get extra space. `cx.stretch` undoes the stretch for things that must stay round.

The camera in `highway/camera.rs` is fitted to footage of the original, and a test checks the receptor positions.

The 3D scene behind the menus is described by `djc-ui/src/stage.rs` and drawn in `djc-gfx/src/stage/`: shadow map, scene, TAA, motion blur and post processing. Models are generated in code. `djc-game/src/street.rs` moves the camera between a `Spot` per screen.

Mural, logo and posters (`art.wgsl`) and the baked light (`stage/bake.rs`) are cached in `assets/art`. `version.txt` holds a hash of their sources; when it does not match, they are generated again at startup, which takes under a minute. Commit the result. Do this on Windows: Linux cannot tell whether the light is still right, as long as the number of corners is the same.

## Screens

A `Screen` implements `nav`, `input`, `update` and `draw`, and returns a `Go` (stay, push, replace, pop, quit). `App` owns the stack and picks the transition from `djc-gfx/src/shift.wgsl`.

`main.rs` opens the window first. `loading.rs` then loads the graphics on one thread and everything else on another, while the system draws the loading screen. Shaders take most of that time: keep constant loops short and call the lighting functions once, as the compiler writes out every copy.

To add one: put it in `screens/`, export it from `screens/mod.rs`, push it from somewhere, and add it to `capture.rs` so it can be rendered without a window.

Controls in `widgets.rs` are immediate mode and belong in `Screen::draw`. The turntable and game keys come from the input thread instead of the window; a screen with text fields returns `true` from `raw` so that typing does not trigger them.

`Screen::hands` says what keyboard and mouse are for. In menus Enter, Esc and the arrows always work, whatever the player put on them. In a song the player's own keys come first, and the mouse is held and turns the platter unless somebody plays with a controller. `screens/patch` is where keys are chosen, and gets every key as `Kind::Key`.

Keys move the crossfader in one of the `FaderKeys` styles. With three keys, its middle is a control of its own (`Control::FaderMiddle`), which the other styles do not have; go through `InputConfig::code` and `control`, which know that. `Settings::keys_known` is for telling players with keys of their own about such a change once (`screens/keys_news.rs`).

## Editor

`Document` holds a `Project` and its undo history. All changes go through `Document::edit`. Charts are in `Arc`s, so an undo step is a full copy of the project. `project.json` belongs to the editor; `song.json` and the charts are written from it, `song.json` last.

`Autoplay` runs the game's own `Session`, `Highway` and `Hud`, so Compose and View look like the game.

A `Mix` is rows of clips positioned in ticks, both on the timeline and in their source, so changing a tempo does not move anything off the beat. `Materials` in `djc-mix` loads the recordings and fits them to the tempo (resampled at once, pitch-preserving a moment later), `plan` turns a mix into a `Plan`, and the audio thread plays that directly. Saving renders the same plan to files.

Player crossfades are stored in the chart, automatic ones in the mix.

Jobs run in a Windows job object, or in a process group with a guard on Linux, so that no child process outlives the game.

### Assisted mapping

Offers moves for sections of four bars: notes for every difficulty, together with the cuts, samples and scratches that make them audible. The user picks, nothing is placed by itself.

- **Listening:** `djc_mix::listen` measures every 16th of all eight stems (`djc_analysis::Steps`) into an `Ear`.
- **Choosing:** `Board` (`djc-edit/src/moves`) finds the sections, how full each one is and which pieces make good samples, and sorts the moves by how well they suit a section. It is made again after every edit, so nothing about it is saved. `Board::placed` recognizes a move by its notes.
- **Making:** a `Move` fills a `Take` with pieces of the songs and things to do, both in 16ths. `Take::level` is what one difficulty plays of it. It leaves out notes that would play silence. Red has samples only, and every difficulty has a red note for each of them; the easier ones hold one over several. Green and blue have nothing but their song, also under a scratch.
- **Placing:** `Made::place` replaces what is in the section, as one edit. Clips get the lane they need by themselves, so the rows keep theirs.
- **Trying out:** `editor/assist` plays and shows a changed copy of the mix and the chart instead of the project. `Music::around` makes the loop, and the jump to another section on the next beat. It may only be changed once the sound card has made the last jump, see `ahead_of_sound`.

`cargo run -p djc-mix --example moves` lists all this for a song and writes the moves to WAV files. `--capture OUT film-assist` films a short session, `--capture OUT assist-3-2-45` takes a picture of the third section with its second choice.

## Releases

`cargo run -p djc-tools -- dist` builds the game, adds the licenses of all libraries and makes the zip. It remaps local paths out of the binary and fails if the user name, computer name or a local path is still in any file. See [releasing.md](releasing.md).

## Profiling

```powershell
$env:RUST_LOG = "warn,djc=debug"; cargo run --release -- --demo SONG_ID
```

writes frame times and audio state to `userdata/log.txt` every few seconds. Release builds have no console, debug builds log there instead.

`--capture captures speed` measures drawing. `DJC_GRAPHICS` picks a graphics card by part of its name.
