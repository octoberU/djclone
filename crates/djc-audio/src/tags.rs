use std::path::Path;
use symphonia::core::formats::{FormatOptions, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::well_known::METADATA_ID_ID3V1;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTag};

/// Empty where the file has no tag.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
}

/// Empty if the file has no tags or cannot be read.
pub fn tags(path: &Path) -> Tags {
    let revisions = revisions(path).unwrap_or_default();
    // Best first.
    let artist: [fn(&StandardTag) -> Option<&str>; 3] = [
        |t| if let StandardTag::Artist(s) = t { Some(s) } else { None },
        |t| if let StandardTag::AlbumArtist(s) = t { Some(s) } else { None },
        |t| if let StandardTag::Composer(s) = t { Some(s) } else { None },
    ];
    Tags {
        title: first(&revisions, &[|t| if let StandardTag::TrackTitle(s) = t { Some(s) } else { None }]),
        artist: first(&revisions, &artist),
    }
}

/// Every set of tags in the file, most reliable first.
fn revisions(path: &Path) -> Option<Vec<MetadataRevision>> {
    let stream = MediaSourceStream::new(Box::new(std::fs::File::open(path).ok()?), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    // The probe also collects the ID3 tags around an mp3.
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
        .ok()?;
    let mut metadata = format.metadata();
    let mut all: Vec<_> = std::iter::from_fn(|| metadata.pop()).collect();
    // `pop` never returns the last one.
    all.extend(metadata.current().cloned());
    // The format's own tags come after the ID3 ones around it. ID3v1 cuts names off at 30 bytes and has no
    // Unicode, so it goes last.
    all.reverse();
    all.sort_by_key(|r| r.info.metadata == METADATA_ID_ID3V1);
    Some(all)
}

/// The first text that is not blank. Tries all of `wanted` on one set of tags before the next set.
fn first(revisions: &[MetadataRevision], wanted: &[fn(&StandardTag) -> Option<&str>]) -> String {
    let blank = |c: char| c.is_whitespace() || c == '\0';
    revisions
        .iter()
        .flat_map(|r| wanted.iter().map(move |w| (r, w)))
        .flat_map(|(r, w)| {
            r.media
                .tags
                .iter()
                .chain(r.per_track.iter().flat_map(|t| &t.metadata.tags))
                .filter_map(|t| t.std.as_ref())
                .filter_map(w)
        })
        .map(|s| s.trim_matches(blank))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, bytes: &[u8]) -> Tags {
        let path = std::env::temp_dir().join(format!("djc-tags-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let tags = tags(&path);
        _ = std::fs::remove_file(path);
        tags
    }

    fn want(title: &str, artist: &str) -> Tags {
        Tags { title: title.into(), artist: artist.into() }
    }

    /// Silent 128 kbit/s frames.
    fn mp3() -> Vec<u8> {
        let mut frame = vec![0; 417];
        frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        frame.repeat(20)
    }

    fn id3v2(frames: &[(&str, &str)]) -> Vec<u8> {
        let mut body = vec![];
        for (id, text) in frames {
            // Encoding 1: UTF-16 with a byte order mark.
            let text: Vec<u8> =
                [1, 0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
            body.extend(id.bytes());
            body.extend((text.len() as u32).to_be_bytes());
            body.extend([0, 0]);
            body.extend(text);
        }
        let n = body.len();
        let mut tag = b"ID3\x03\0\0".to_vec();
        tag.extend([21, 14, 7, 0].map(|shift| (n >> shift) as u8 & 0x7F));
        tag.extend(body);
        tag
    }

    fn id3v1(title: &str, artist: &str) -> Vec<u8> {
        let mut tag = vec![0; 128];
        tag[..3].copy_from_slice(b"TAG");
        tag[3..][..title.len()].copy_from_slice(title.as_bytes());
        tag[33..][..artist.len()].copy_from_slice(artist.as_bytes());
        tag
    }

    #[test]
    fn id3v2_in_front_of_an_mp3_is_found() {
        let file = [id3v2(&[("TIT2", "パステルハウス"), ("TPE1", " かめりあ \0")]), mp3()].concat();
        assert_eq!(read("v2.mp3", &file), want("パステルハウス", "かめりあ"));
    }

    #[test]
    fn id3v1_only_fills_the_gaps() {
        let old = id3v1("A title cut off after thirty l", "Old Artist");
        let both = [id3v2(&[("TIT2", "A title cut off after thirty letters")]), mp3(), old.clone()].concat();
        assert_eq!(read("both.mp3", &both), want("A title cut off after thirty letters", "Old Artist"));
        assert_eq!(read("v1.mp3", &[mp3(), old].concat()), want("A title cut off after thirty l", "Old Artist"));
    }

    #[test]
    fn artist_falls_back_to_album_artist_then_composer() {
        let read = |name: &str, frames: &[(&str, &str)]| read(name, &[id3v2(frames), mp3()].concat());
        assert_eq!(read("all.mp3", &[("TCOM", "c"), ("TPE2", "b"), ("TPE1", "a"), ("TIT2", "t")]), want("t", "a"));
        assert_eq!(read("two.mp3", &[("TCOM", "c"), ("TPE2", "b"), ("TPE1", " ")]), want("", "b"));
        assert_eq!(read("one.mp3", &[("TCOM", "c")]), want("", "c"));
    }

    #[test]
    fn files_that_say_nothing_give_empty_tags() {
        assert_eq!(tags(Path::new("does-not-exist.mp3")), Tags::default());
        assert_eq!(tags(&std::env::temp_dir()), Tags::default());
        assert_eq!(read("empty.mp3", b""), Tags::default());
        assert_eq!(read("garbage.mp3", b"this is not audio"), Tags::default());
        assert_eq!(read("untagged.mp3", &mp3()), Tags::default());
    }
}
