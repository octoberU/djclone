use super::*;
use djc_core::{Effect, FaderChange, FaderPos, PPQ};
use std::fs;

const XML: &[u8] = br#"<TrackList><Track><FolderLocation>Audio\Audiotracks\DJH1234</FolderLocation>
<MixArtist>str_artist</MixArtist><MixName>STR_TITLE</MixName><BPM>120</BPM>
<TrackDuration>90</TrackDuration><PreviewLoopPointStartInBars>3</PreviewLoopPointStartInBars>
<FSSampleStreamAss Sample="3">1</FSSampleStreamAss></Track></TrackList>"#;

fn markup(events: &[(f32, u32, f32, u32)]) -> Vec<u8> {
    let mut words = vec![2, 0, events.len() as u32, 0];
    for &(pos, kind, len, extra) in events {
        words.extend([pos.to_bits(), kind, len.to_bits(), extra]);
    }
    words.into_iter().flat_map(u32::to_be_bytes).collect()
}

#[test]
fn freestyle_stem_markers_are_visual_only() {
    let bytes = markup(&[(0.0, 17, 1.0, 0), (0.0, 31, 0.25, 0), (0.125, 32, 0.5, 0), (0.5, 31, 0.25, 0)]);
    let mut c = chart::decode(&bytes, true, &HashMap::new()).unwrap().chart;
    let compiled = c.compile(&djc_core::TempoMap::constant(120.0, 0.0)).unwrap();
    assert_eq!(compiled.mix_markers, [(Lane::Green, 0.0, 0.5), (Lane::Blue, 0.25, 1.25), (Lane::Green, 1.0, 1.5)]);
    assert!(compiled.notes.is_empty() && compiled.fader.is_empty());
    let saved = serde_json::to_vec(&c).unwrap();
    assert_eq!(serde_json::from_slice::<djc_core::Chart>(&saved).unwrap(), c);
    let key = crate::scores::fingerprint(&c);
    c.mix_green.clear();
    c.mix_blue.clear();
    assert_eq!(key, crate::scores::fingerprint(&c));
}

#[test]
fn quick_crossfades_of_the_first_game_are_spikes() {
    // In beats: when, where to (0 is right, 1 the middle, 2 left).
    let decode = |moves: &[(f32, u32)], marks: &[(f32, u32, f32, u32)], sequel| {
        let ends = moves.iter().skip(1).map(|m| m.0).chain([32.0]);
        let moves = moves.iter().zip(ends).map(|(m, end)| (m.0 / 4.0, 9 + m.1, (end - m.0) / 4.0, 0));
        let events: Vec<_> = moves.chain(marks.iter().copied()).collect();
        let c = chart::decode(&markup(&events), sequel, &HashMap::new()).unwrap().chart;
        let beats = |list: &[djc_core::FaderChange]| -> Vec<(f32, FaderPos)> {
            list.iter().map(|f| (f.tick as f32 / PPQ as f32, f.pos)).collect()
        };
        (
            beats(&c.fader),
            beats(&c.spikes.iter().map(|s| djc_core::FaderChange { tick: s.tick, pos: s.pos }).collect::<Vec<_>>()),
        )
    };
    use FaderPos::*;
    // As at the end of a real chart, then one that stays for a quarter, which is a crossfade.
    let moves = [(0.0, 1), (4.0, 0), (4.0625, 1), (4.25, 0), (4.3125, 1), (8.0, 0), (8.25, 1)];
    let (fader, spikes) = decode(&moves, &[], false);
    assert_eq!(spikes, [(4.0, Right), (4.25, Right)]);
    assert_eq!(fader, [(8.0, Right), (8.25, Center)], "it is in the middle from the start");
    // Straight back to the middle from a side, in even steps, and at last to the other side.
    let moves = [(0.0, 2), (4.0, 1), (4.125, 2), (4.25, 1), (4.375, 2), (8.0, 1), (8.125, 0)];
    let (fader, spikes) = decode(&moves, &[], false);
    assert_eq!(spikes, [(4.0, Center), (4.25, Center)]);
    assert_eq!(fader, [(0.0, Left), (8.0, Center), (8.125, Right)]);
    // The second game says what is a spike, and the moves of the game itself stay as they are.
    let moves = [(0.0, 1), (4.0, 0), (4.0625, 1), (8.0, 0), (8.0625, 1)];
    assert_eq!(decode(&moves, &[], true).1, []);
    let (fader, spikes) = decode(&moves, &[(0.9, 51, 0.5, 0)], false);
    assert_eq!((fader, spikes), (vec![], vec![(8.0, Right)]));
}

#[test]
fn spikes_in_a_row_go_from_side_to_side_with_the_lanes_in_the_middle() {
    use FaderPos::*;
    // Each move lasts until the next one, as in all real charts. 0 to 2 are crossfades, 18 to 20 spikes left, right and
    // to the middle.
    let decode = |moves: &[(f32, u32)]| {
        let ends = moves.iter().skip(1).map(|m| m.0).chain([32.0]);
        let events: Vec<_> =
            moves.iter().zip(ends).map(|(m, end)| (m.0 / 4.0, 9 + m.1, (end - m.0) / 4.0, 0)).collect();
        let c = chart::decode(&markup(&events), true, &HashMap::new()).unwrap().chart;
        c.check().unwrap();
        let beat = |t: Tick| t as f32 / PPQ as f32;
        let spikes: Vec<_> = c.spikes.iter().map(|s| (beat(s.tick), s.pos, beat(s.len))).collect();
        (c.fader.iter().map(|f| (beat(f.tick), f.pos)).collect::<Vec<_>>(), spikes)
    };
    let (fader, spikes) = decode(&[(0.0, 2), (4.0, 19), (4.25, 18), (4.5, 19), (4.75, 18), (5.0, 0)]);
    assert_eq!(fader, [(0.0, Left), (4.0, Center), (5.0, Right)]);
    assert_eq!(spikes, [(4.0, Right, 0.25), (4.25, Left, 0.25), (4.5, Right, 0.25), (4.75, Left, 0.25)]);
    // A single one comes back to the side, or to the middle.
    let (fader, spikes) = decode(&[(0.0, 0), (4.0, 18), (4.25, 0), (8.0, 20), (8.125, 0), (9.0, 18), (9.25, 1)]);
    assert_eq!(fader, [(0.0, Right), (9.0, Center)]);
    assert_eq!(spikes, [(4.0, Left, 0.25), (8.0, Center, 0.125), (9.0, Left, 0.25)]);
}

#[test]
fn interprets_bars_directions_effects_and_spikes() {
    let bytes = markup(&[
        (0.0, 2, 0.03125, 0),
        (0.25, 3, 0.03125, 0),
        (0.5, 11, 1.0, 0),
        (1.0, 28, 0.0625, 0),
        (1.5, 12, 0.5, 0),
        (1.5, 0x06000009, 0.5, 0),
        (2.0, 17, 1.0, 0),
        (3.0, 15, 1.0, 0),
        (3.0, 1, 0.25, 0),
    ]);
    let c = chart::decode(&bytes, true, &HashMap::new()).unwrap().chart;
    c.validate().unwrap();
    assert_eq!(c.notes[0].lane, Lane::Red);
    assert_eq!(c.notes[1].tick, PPQ);
    assert_eq!(c.notes[1].kind.dir(), Some(djc_core::ScratchDir::Up));
    assert_eq!(c.fader[0].pos, FaderPos::Left);
    assert_eq!(c.spikes[0].pos, FaderPos::Right);
    assert_eq!(c.effects[0].effect, Effect::Delay);
    assert_eq!(c.free_fader[0].len, 4 * PPQ);
    assert_eq!(c.euphoria[0].tick, 12 * PPQ);
    assert_eq!(c.notes[2].kind, NoteKind::Hold { len: PPQ });
    assert!(chart::decode(&bytes[..bytes.len() - 1], true, &HashMap::new()).is_err());
    assert!(chart::decode(&markup(&[(f32::NAN, 1, 0.0, 0)]), false, &HashMap::new()).is_err());
}

#[test]
fn crossfades_marked_as_automatic_are_not_for_the_player() {
    use FaderPos::*;
    let auto = |c: &Chart| c.auto_fader.iter().map(|a| (a.span.tick, a.span.len, a.pos)).collect::<Vec<_>>();
    let decode = |events: &[_], sequel| chart::decode(&markup(events), sequel, &HashMap::new()).unwrap().chart;
    // As on Medium: the player goes left, the game to the right and back, with a spike.
    let mut events = vec![
        (0.0, 10, 1.0, 0),
        (1.0, 11, 1.0, 0),
        (2.0, 9, 0.25, 0),
        (2.25, 28, 0.0625, 0),
        (2.3125, 11, 0.6875, 0),
        (3.0, 10, 1.0, 0),
    ];
    let all = decode(&events, true);
    assert_eq!((all.fader.len(), all.spikes.len(), all.auto_fader.len()), (4, 0, 0), "Expert has no marks");
    events.extend([(2.0, 23, 0.25, 0), (2.25, 23, 0.0625, 0)]);
    let c = decode(&events, true);
    let by_hand = [FaderChange { tick: 4 * PPQ, pos: Left }, FaderChange { tick: 12 * PPQ, pos: Center }];
    assert_eq!((&c.fader[..], c.spikes.len()), (&by_hand[..], 0));
    assert_eq!(auto(&c), [(8 * PPQ, PPQ, Right), (9 * PPQ, PPQ / 4, Right)]);
    c.check().unwrap();

    // Without a side left to go to, the crossfader is not used at all.
    events.extend([(1.0, 23, 1.0, 0), (2.3125, 23, 0.6875, 0)]);
    let c = decode(&events, true);
    assert!(c.fader.is_empty() && c.spikes.is_empty());
    assert_eq!(auto(&c).len(), 6);

    // DJ Hero marks stretches. A move that goes on after one belongs to the player.
    events.truncate(6);
    events.push((1.0, 51, 2.5, 0));
    let c = decode(&events, false);
    assert_eq!(auto(&c).len(), 6, "only the middle is left");
    events.push((4.0, 9, 1.0, 0));
    let c = decode(&events, false);
    assert_eq!((auto(&c).len(), &c.fader[..]), (4, &[FaderChange { tick: 16 * PPQ, pos: Right }][..]));
    assert!(decode(&events, true).auto_fader.is_empty(), "the number means nothing in the second game");
}

fn entry(buf: &mut [u8], name: &str, block: u32, size: u32, dir: bool) -> usize {
    let n = (33 + name.len()).next_multiple_of(2);
    buf[0] = n as u8;
    buf[2..6].copy_from_slice(&block.to_le_bytes());
    buf[10..14].copy_from_slice(&size.to_le_bytes());
    buf[25] = if dir { 2 } else { 0 };
    buf[32] = name.len() as u8;
    buf[33..33 + name.len()].copy_from_slice(name.as_bytes());
    n
}

fn image() -> Vec<u8> {
    let mut iso = vec![0; 28 * 2048];
    iso[16 * 2048..16 * 2048 + 7].copy_from_slice(b"\x01CD001\x01");
    entry(&mut iso[16 * 2048 + 156..], "\0", 18, 2048, true);
    iso[17 * 2048..17 * 2048 + 7].copy_from_slice(b"\xffCD001\x01");
    for (i, name) in ["PS3_GAME", "USRDIR", "PS3"].into_iter().enumerate() {
        entry(&mut iso[(18 + i) * 2048..], name, 19 + i as u32, 2048, true);
    }
    let dir = &mut iso[21 * 2048..];
    let n = entry(dir, "DISC0.IMG;1", 22, 2048, false);
    entry(&mut dir[n..], "DISC0.IMG;1", 23, 5 * 2048, false);
    let img = &mut iso[22 * 2048..];
    img[..16].copy_from_slice(b"FSG-FILE-SYSTEM\0");
    img[32..36].copy_from_slice(&2048u32.to_be_bytes());
    let chart = markup(&[(1.0, 0, 0.03125, 0), (2.0, 16, 0.5, 3)]);
    let files: [(u32, &[u8]); 6] = [
        (0x0cb42ba3, XML),
        (0x700e2439, b"audio"),
        (0xa61acac4, &chart),
        (0x1594df8b, b"samples"),
        (0x6a43920f, b"STR_ARTIST\r\nSTR_TITLE\r\n"),
        (0x1f5c75a5, b"Artist\0Title\0"),
    ];
    img[44..48].copy_from_slice(&(files.len() as u32).to_be_bytes());
    for (i, (hash, bytes)) in files.into_iter().enumerate() {
        let node = 56 + i * 8;
        let desc = 128 + i * 8;
        img[node..node + 4].copy_from_slice(&hash.to_be_bytes());
        img[node + 4..node + 8].copy_from_slice(&(0x02000000 | desc as u32).to_be_bytes());
        img[desc..desc + 4].copy_from_slice(&(i as u32).to_be_bytes());
        img[desc + 4..desc + 8].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
        let at = 2048 + i * 1024;
        img[at..at + bytes.len()].copy_from_slice(bytes);
    }
    iso
}

#[test]
fn discovers_split_disc_images_once_and_reads_only_the_requested_data() {
    let dir = std::env::temp_dir().join(format!("djclone-isos-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let iso = image();
    fs::write(dir.join("damaged.iso"), &iso[..iso.len() - 1]).unwrap();
    fs::write(dir.join("backup.iso.bak"), &iso).unwrap();
    let mut library = Library::default();
    library.discs(&dir).unwrap();
    assert!(library.songs.is_empty());
    fs::write(dir.join("My own backup (2).iSo"), &iso).unwrap();
    library.discs(&dir).unwrap();
    assert_eq!(library.songs.len(), 1);
    fs::write(dir.join("another copy.ISO"), &iso).unwrap();
    let mut library = Library::default();
    library.discs(&dir).unwrap();
    assert_eq!(library.songs.len(), 1);
    let song = &library.songs[0];
    assert_eq!(song.id, "djh2-1234");
    assert_eq!(song.file.artist(), "Artist");
    assert_eq!(song.file.title(), "Title");
    assert_eq!(song.file.preview, 6.0);
    assert_eq!(song.stems()[0].as_ref().unwrap().read().unwrap(), b"audio");
    let (_, cues) = song.disc_samples(Difficulty::Hard).unwrap().unwrap();
    assert_eq!((cues[0].lane, cues[0].index, cues[0].start, cues[0].end), (2, 3, 4.0, 5.0));
    assert!(song.compiled(Difficulty::Hard).is_ok());
    assert!(song.unpack(&dir.join("edit")).is_err());
    fs::remove_dir_all(dir).unwrap();
    assert!(song.chart(Difficulty::Hard).is_err());
}

#[test]
fn first_game_uses_joliet_and_combines_common_charts_with_ps3_audio() {
    // The primary tree is empty. The supplementary tree has the deeply nested files.
    let mut iso = vec![0; 38 * 2048];
    iso[16 * 2048..16 * 2048 + 7].copy_from_slice(b"\x01CD001\x01");
    entry(&mut iso[16 * 2048 + 156..], "\0", 18, 2048, true);
    iso[17 * 2048..17 * 2048 + 7].copy_from_slice(b"\x02CD001\x01");
    iso[17 * 2048 + 88..17 * 2048 + 91].copy_from_slice(b"%/@");
    entry(&mut iso[17 * 2048 + 156..], "\0", 19, 2048, true);
    let mut offsets = [0; 38];
    let mut add = |parent: usize, name: &str, block: usize, bytes: &[u8]| {
        let wide: String = name.chars().flat_map(|c| ['\0', c]).collect();
        let dir = bytes.is_empty();
        let size = if dir { 2048 } else { bytes.len() as u32 };
        let at = parent * 2048 + offsets[parent];
        offsets[parent] += entry(&mut iso[at..], &wide, block as u32, size, dir);
        iso[block * 2048..block * 2048 + bytes.len()].copy_from_slice(bytes);
    };
    add(19, "PS3_GAME", 20, &[]);
    add(20, "USRDIR", 21, &[]);
    for (base, folder) in [(22, "COMMON"), (28, "PS3")] {
        for (i, name) in [folder, "Audio", "Audiotracks", "DJH1234", "SinglePlayer", "Medium"].into_iter().enumerate() {
            add(if i == 0 { 21 } else { base + i - 1 }, name, base + i, &[]);
        }
    }
    add(24, "TrackListing.xml", 34, XML);
    add(27, "MARKUP_MAIN_P1_4.FSGMUB", 35, &markup(&[(1.0, 1, 0.0625, 0)]));
    add(33, "AUDIOTRACK_MAIN.FSB", 36, b"bank");
    let path = std::env::temp_dir().join(format!("djclone-joliet-{}.iso", std::process::id()));
    fs::write(&path, iso).unwrap();
    let mut songs = vec![];
    catalogue(&path, |song| songs.push(song.unwrap())).unwrap();
    assert_eq!(songs.len(), 1);
    assert_eq!(songs[0].id, "djh1-1234");
    assert_eq!(songs[0].chart(Difficulty::Expert).unwrap().notes[0].lane, Lane::Blue);
    assert_eq!(songs[0].stems()[0].as_ref().unwrap().read().unwrap(), b"bank");
    fs::remove_file(path).unwrap();
}
