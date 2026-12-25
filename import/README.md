# Importing music

Makes a playable song with automatic charts from one recording, without the editor.

1. Put an MP3, WAV, FLAC or Ogg Vorbis file in this folder.
2. Run:

   ```powershell
   cargo run --release -p djc-tools -- import
   ```

3. The first run writes a `.json` file next to each new recording. Fill in title, artist and source.
4. Run it again. The song is now in `songs/`.

The importer finds tempo and first beat, splits the audio into low, mid and high bands for the three lanes, and charts every difficulty from the onsets. Swung sixteenths are detected. Songs with a changing tempo will drift; use the editor for those.

If the notes are off the beat:

```powershell
cargo run --release -p djc-tools -- beat FILE
```

This lists the tempos that fit. Set `bpm` and `first_beat` (seconds) in the `.json` file and import again. Importing again overwrites the song's charts.

Only share songs whose license allows it.

`import/menu-sounds/` holds the source recordings for `tools/menu_sounds.py`. They are not in the repository.
