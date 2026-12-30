# Releasing

1. Raise `version` in `Cargo.toml`, and run `cargo check` so that `Cargo.lock` follows.
2. Build the zip:

   ```powershell
   cargo run -p djc-tools --offline -- dist
   ```

3. Unpack it into an empty folder and play a song from there.
4. Share `dist/DJ-Clone-<version>-Windows.zip`. Nothing else: only `dist` removes local paths from the program, builds in `target/` contain the name of the Windows user.

`dist` also updates `dist/DJ Clone/` for a quick try. It replaces the program and its assets and leaves songs, exports, scores and settings alone. While the game runs from there, only the zip is made.

The version with the date of the build (UTC) is in the credits, in the first line of `userdata/log.txt` and in the properties of the program.

## On GitHub

`.github/workflows/build.yml` runs the format check, the lints and the tests for every push to `main` and every pull request, and builds the zip. It is under **Artifacts** on the page of the run.

It does the same for Linux, in Ubuntu 22.04, so that the program also starts on systems of that age.

A release has one zip for every system:

| System | Zip |
| --- | --- |
| Windows | `DJ-Clone-<version>-Windows.zip` |
| Linux | `DJClone-<version>-Linux.zip` |

The game updates itself from the one with the ending of its system. Only the name for Windows may start with `DJ-Clone-`: versions 0.2.0 and 0.2.1 refuse a release with two of those.

Another system needs an ending in `djc-jobs/src/update/release.rs`, and in `build.yml` a job that uploads its zip as `DJ-Clone-<system>` and its name in the list of the `release` job.

To release a version, raise `version` in `Cargo.toml`, run `cargo check`, and commit both `Cargo.toml` and `Cargo.lock`: the build on GitHub fails if they do not match. Push the commit and wait until its build has passed. Then push a tag with the same number. Its message says what is new, one line with `- ` per change. Write it into a file, here `notes.txt`:

```powershell
git tag -a v0.1.0 -F notes.txt
```

```powershell
git push origin v0.1.0
```

This makes a draft release with all zips and the message as its description, which the game shows before it asks the player to update. Headings, lists, bold text, code and links work there; pictures, tables and emoji do not. Try the zips, then publish the draft on GitHub, with **Set as the latest release** on. Players get it from that moment on.

Do not start with **Draft a new release** on GitHub's page. Publishing that makes the tag, and only then is the zip built and added, without anyone having tried it. It works, but until then the release is empty. The game ignores a release without a zip.

### What the updater needs

Players' games look at the [latest release](https://github.com/octoberU/djclone/releases/latest) when they start.

- The repository has to be public. Otherwise nobody finds an update, and nobody sees an error either.
- The tag is `v` and three numbers, higher than before. Every release needs a new number: a new build of the same version is not an update.
- There is exactly one zip for each system. GitHub adds its checksum by itself.
- Drafts and pre-releases are not offered to anyone.
- A bad release: publish a fixed one with a higher number. Deleting it only helps those who do not have it yet.
- Versions without the updater have to be replaced by hand once.

Whoever controls the GitHub account can send a program to every player. Turn on two-factor authentication. The checksum does not help against that, only against damaged downloads.

To try the updater without GitHub:

```powershell
cargo run -p djc-tools -- try-update
```

It builds versions 0.0.1 and 0.0.2 and takes the place of GitHub until it is closed. Start the game it names, and update it.

## On a second computer

Things that this project was never tested with:

- Windows 10, and a computer that never had developer tools
- An AMD RX 7000 or 9000, an older AMD, an Intel Arc and an older Nvidia card: does the game start, does **Settings > Editor tools** choose the right set, and does splitting a song work?
- A Windows user whose name has spaces or letters like é
- Linux with a real turntable, sound card and desktop: only simulated turntables, a sound card without hardware and a virtual screen were tried, see [linux.md](linux.md)
- The warning of Windows about an unknown publisher: does the way in `Read me.txt` still work?

## Before publishing the source

- `cargo run -p djc-tools --offline -- private` looks for the name of the user, the computer and local paths in everything that `.gitignore` does not leave out. It does not know your real name or email address.
- Git writes a name and an email address into every commit. Without settings it makes them up from the user and computer name. Set both for this project before the first commit, with an address that belongs to nobody:

  ```powershell
  git config user.name "DJ Clone"
  ```

  ```powershell
  git config user.email "noreply@example.com"
  ```

- The code has the MIT license, but not the sounds, see `assets/LICENSE.txt`. Never commit `sounds/` or `import/menu-sounds/`: the [license](https://opentracks.com/en/help/articles/license/) of the recordings does not allow sharing them as audio files.

## Signing

Windows warns about programs without a signature from a known publisher. A certificate shows the legal name of its owner to everyone. [SignPath Foundation](https://signpath.org) signs open source projects with its own name instead, which needs a public repository with an open source license. New files can still get the warning until enough people have downloaded them.
