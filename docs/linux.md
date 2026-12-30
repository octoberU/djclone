# Linux

[How it differs](architecture.md#systems) from Windows, and what players need to know, is in the `Read me.txt` of the package (`crates/djc-tools/player/`).

```sh
sudo apt install gcc libc6-dev pkg-config libasound2-dev
```

```sh
cargo run --release
```

```sh
cargo run -p djc-tools -- dist
```

makes `dist/DJClone-<version>-Linux.zip`. It runs on systems with the same C library or a newer one, so the package for others is built in Ubuntu 22.04.

## On Windows, with Docker

```powershell
docker build -t djclone-linux tools/linux
```

```powershell
docker run --rm -v "${PWD}:/src" -v djclone-target:/target -v djclone-cargo:/root/.cargo/registry djclone-linux cargo test --workspace --locked
```

The container has Vulkan without a graphics card, so `--capture` works too. `xvfb-run` gives the game a screen.

## Turntables

| Turntable | How it is read | Needs |
| --- | --- | --- |
| Santroller | `xpad` driver of the kernel, evdev | |
| Xbox 360 with a wireless receiver | `xpad`, evdev | |
| PS3 | hidraw | A rule for udev, see `Read me.txt` |
| PS3, kernels from 2026 on | hid-sony driver, evdev | Used without the rule |

Behind a wireless receiver, a turntable looks like every other controller. It is recognized by the first press of a platter button, which also sets a trigger to a small number. Until then the platter does nothing.

Without hardware, `tools/linux/turntables.py` makes each of them with `uinput`, as the drivers present them, while `cargo run -p djc-input --example monitor` prints what the game sees.

```sh
sudo python3 tools/linux/turntables.py santroller
```

## Not tried yet

- A real turntable of any kind
- A real sound card, and **Sound output: Exclusive**, which opens the card directly and can be refused while something else plays
- A desktop with only Wayland
- AMD and Intel graphics cards
