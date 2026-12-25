# Releasing

1. Raise `version` in `Cargo.toml`.
2. Build the zip:

   ```powershell
   cargo run -p djc-tools --offline -- dist
   ```

3. Unpack it into an empty folder and play a song from there.
4. Share `dist/DJ-Clone-<version>-<date>.zip`. Nothing else: only `dist` removes local paths from the program, builds in `target/` contain the name of the Windows user.

`dist` also updates `dist/DJ Clone/` for a quick try. It replaces the program and its assets and leaves songs, exports, scores and settings alone. While the game runs from there, only the zip is made.

The version with the date of the build (UTC) is in the name of the zip, in the credits, in the first line of `userdata/log.txt` and in the properties of the program.

## On GitHub

`.github/workflows/build.yml` runs the format check, the lints and the tests for every push to `main` and every pull request, and builds the zip. It is under **Artifacts** on the page of the run.

To release a version, raise `version` in `Cargo.toml`, commit, and push a tag with the same number:

```powershell
git tag v0.1.0
```

```powershell
git push origin v0.1.0
```

This makes a draft release with the zip. Try it, then publish the draft on GitHub.

## On a second computer

Things that this project was never tested with:

- Windows 10, and a computer that never had developer tools
- An AMD RX 7000 or 9000, an older AMD, an Intel Arc and an older Nvidia card: does the game start, does **Settings > Editor tools** choose the right set, and does splitting a song work?
- A Windows user whose name has spaces or letters like é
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
