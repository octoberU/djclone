# External tools

The editor runs two programs in the background. Both are optional, and too large for the release (up to 5 GB). **Settings > Editor tools** downloads them, and so does **GET TOOLS** in the Mix tab.

| Program | Used for |
| --- | --- |
| [Ultimate Vocal Remover](https://github.com/Anjok07/ultimatevocalremovergui) 6 with `htdemucs` | Stems |
| [Mapperatorinator](https://github.com/OliBomby/Mapperatorinator) v32 with Python 3.10 and PyTorch | Beat and tempo |

## Graphics cards

`djc-jobs/src/kit.rs` picks a set by the names of the graphics chips. The player can choose another one. All sets use the same models.

| Set | Stems | Beats | Download |
| --- | --- | --- | --- |
| Nvidia RTX 50 | UVR for RTX 50 | Graphics card | 5.0 GB |
| Nvidia GTX 16 to RTX 40 | UVR | Graphics card | 4.9 GB |
| Older Nvidia, or no graphics card | UVR | Processor | 3.1 GB |
| AMD RX 7000 and 9000 | UVR for AMD | Processor | 4.4 GB |
| Older AMD, or Intel Arc | UVR with DirectML | Processor | 1.6 GB |

On Linux there is no DirectML, so older AMD cards and Intel Arc use the processor. The AMD set also covers the RX 6800 and 6900. UVR for Linux is new, and its author has not tried the builds for AMD and RTX 50 on such cards. The downloads are 6.3, 6.1, 3.7 and 7.0 GB, because PyTorch needs CUDA as separate packages there.

On the processor, 60 seconds of music took 64 s on a Ryzen AI 9 HX 370, and 21 s on an RTX 5080. The tempo was the same. PyTorch for AMD on Windows needs Python 3.12, and Mapperatorinator recommends 3.10.

## Where they are

The first of these folders that exists:

1. `external` next to the game or in a folder above it, like in this project
2. `%LOCALAPPDATA%\DJ Clone\tools`, or `~/.local/share/DJ Clone/tools` on Linux, created by the download

If UVR 6 is already installed on the computer (on Linux: in `~/UVR6`), that one is used, and only its model is downloaded.

| In that folder | |
| --- | --- |
| `uvr/` | Ultimate Vocal Remover |
| `models/uvr/` | `htdemucs`. `uvr/models/` works too |
| `mapper-env/` | Python with its packages. A virtual environment works too |
| `mapperatorinator/`, `models/mapperatorinator-v32/` | Mapperatorinator and its model |
| `downloads/` | Until they are installed |
| `made by DJ Clone.txt` | The game may delete the contents of this folder |

## Downloading

- `djc-jobs/tools.json` and `tools-linux.json` have the address, size and SHA-256 of every file. They come from the publishers of the programs, and nothing is used before its checksum is right.
- A `.part` file continues where it ended after a pause, a lost connection or closing the game. After a power cut, up to 16 MB are downloaded again.
- `download.json` remembers the set, and whether to go on by itself the next time the game starts.
- Beats are unpacked into `unfinished/`, tried on a few clicks, and then moved into place. `uvr-unfinished` exists while the UVR installer runs. A half-installed tool is never used.

To change a version, edit `tools/tool_list.py` or `tools/python-packages.txt`, then run

```powershell
python tools/tool_list.py
```

and test the sets in an empty folder. `check` asks whether every file is still online and can be continued. Only the two small `.zip` files with source code cannot.

```powershell
cargo run -p djc-jobs --example get_tools -- check
```

`DJC_OWN_TOOLS` ignores a UVR that is already installed. The UVR installer replaces the entry of another UVR 6 in Windows' list of apps.

```powershell
$env:DJC_OWN_TOOLS = 1; cargo run -p djc-jobs --example get_tools -- C:\test Rtx50
```

```powershell
cargo run -p djc-jobs --example tools -- C:\test SONG
```

## Results

Results are cached by file contents in `userdata/cache/`, so a recording is only processed once.

Mapperatorinator returns osu! timing points, rounded to 10 ms and about 22 ms early. `djc-analysis/src/timing.rs` corrects the offset, fixes half-tempo stretches and snaps the beats to nearby onsets.
