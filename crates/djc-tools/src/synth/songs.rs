//! Patterns of the demo songs.

use super::voices::Voice;
use super::{Drums, Section, Tune};
use djc_core::Effect;

const MINOR: [f32; 7] = [0.0, 2.0, 3.0, 5.0, 7.0, 8.0, 10.0];
const DORIAN: [f32; 7] = [0.0, 2.0, 3.0, 5.0, 7.0, 9.0, 10.0];
const ARTIST: &str = "DJ Clone House Band";

/// Defaults for sections.
const REST: Section = Section {
    bars: 8,
    drums: Drums::Full,
    bass: "",
    green: "",
    red: "",
    blue: "",
    fill: "",
    fader: "C",
    effects: false,
};

pub fn all() -> [Tune; 3] {
    [night_bus(), dust_circuit(), overpass()]
}

fn night_bus() -> Tune {
    const BASS: &str = "x-..x-.xx-..x.x-x-..x-.xx-..x.xx";
    const RIFF: &str = "X..x..x.X..x..x.X..x..x.X.x.x.x.";
    const HOOK: &str = "X-----x-..x...x.X-----x-....x.x.";
    const CHORDS: &str = "..X...X...X...X...X...X...X.x.X.";
    const SECTIONS: &[Section] = &[
        Section { bars: 4, drums: Drums::Light, green: "X...x...X...x...X...x...X...x...", ..REST },
        Section { bass: BASS, green: RIFF, fill: "................ssssssss........", ..REST },
        Section {
            bass: BASS,
            green: RIFF,
            red: CHORDS,
            blue: HOOK,
            fill: "X...X...X...X...ssssssssssss....",
            fader: "CCCCCCCCLLLLCCCC",
            ..REST
        },
        Section {
            bass: BASS,
            blue: "X-----x-..x...x.X-------x.x.x.x.",
            red: "....X.......X.......X.......X.X.",
            fill: "f-------........ffffffffffff....",
            fader: "RRRRRRRRRRCCCCCC",
            ..REST
        },
        Section {
            drums: Drums::Light,
            bass: "X---------------X---------------",
            green: "X-----------....X-----------....",
            blue: "................X...x...x...x...",
            red: "",
            fill: "................ffffffffffff....",
            fader: "CCCCCCCC",
            effects: true,
            ..REST
        },
        Section {
            bass: BASS,
            green: "X..x..x.X..x..x.XxXx..x.X.x.xxxx",
            red: CHORDS,
            blue: HOOK,
            fill: "X.X.X.X.X.X.X.X.ssssssssssss....",
            fader: "CCCCLLCCCCCCRRCC",
            ..REST
        },
        Section {
            bass: BASS,
            green: RIFF,
            red: "X.....X...X.....X.....X...X.X.X.",
            blue: "X-----x-..x.x.x.X-----x-x.x.xxxx",
            fill: "X...X...X...X...ssssssssssssssss",
            fader: "LLLLCCCCRRRRCCCC",
            ..REST
        },
        Section {
            bars: 4,
            drums: Drums::Light,
            bass: "X---------------X---------------",
            green: "X...x...X...x...X...............",
            blue: "................X-----------....",
            ..REST
        },
    ];
    Tune {
        id: "night-bus-vs-paper-lanterns",
        tracks: [("Night Bus", ARTIST), ("Paper Lanterns", ARTIST)],
        genre: "House",
        bpm: 122.0,
        roots: [45.0, 41.0, 48.0, 43.0],
        scale: MINOR,
        kick: "X...X...X...X...",
        snare: "....X.......X...",
        hat: "x.X.x.X.x.X.x.X.",
        green_voice: Voice::Pluck,
        blue_voice: Voice::Vox,
        green_tune: &[0, 2, 4, 7, 4, 2, 6, 4, 0, 2, 4, 9, 7, 4, 2, 4, 6],
        blue_tune: &[4, 6, 7, 4, 2, 4, 6, 7, 9],
        swing: 0.0,
        effects: [Effect::Filter, Effect::BeatRoll],
        sections: SECTIONS,
    }
}

/// Slow breakbeat with swing and many scratches.
fn dust_circuit() -> Tune {
    const BASS: &str = "X--..x-.X-....x-X--..x-.X-..x.x-";
    const KEYS: &str = "X...x..x..x.....X...x..x..x.x...";
    const HOOK: &str = "..X.x.X-....X...x.X.x.X-........";
    const SECTIONS: &[Section] = &[
        Section { bars: 4, drums: Drums::Light, blue: "X-------........X-------........", ..REST },
        Section {
            bass: BASS,
            green: KEYS,
            red: "............s-s-............ssss",
            fill: "s-s-s-s-........s-s-s-s-s-s-....",
            ..REST
        },
        Section {
            bass: BASS,
            green: KEYS,
            blue: HOOK,
            red: "",
            fill: "s-s-s-s-s-s-....ffffffffffff....",
            fader: "CCCCCCCCCCLLCCCC",
            ..REST
        },
        Section {
            bass: BASS,
            blue: "X.x.X-x.X.x.X-..X.x.X-x.X-------",
            red: "........X...........X...X.......",
            fill: "ssssssss........ssssssssssss....",
            fader: "RRRRCCCCRRRRCCCC",
            ..REST
        },
        Section {
            drums: Drums::Light,
            bass: "X---------------X-------X-------",
            green: "X...x...x...x...X-----------....",
            red: "",
            fill: "s-s-s-s-........s-s-s-s-ssss....",
            effects: true,
            ..REST
        },
        Section {
            bass: BASS,
            green: "X.x.x..x..x.X.x.X...x.xx..x.x.x.",
            blue: HOOK,
            red: "X...............X...............",
            fill: "ssssssssssss....s-s-s-s-ssssssss",
            fader: "LLLLRRRRLLRRCCCC",
            ..REST
        },
        Section {
            bars: 4,
            drums: Drums::Light,
            bass: "X---------------X---------------",
            green: "X-----------....X-----------....",
            ..REST
        },
    ];
    Tune {
        id: "dust-circuit-vs-low-tide",
        tracks: [("Dust Circuit", ARTIST), ("Low Tide", ARTIST)],
        genre: "Breaks",
        bpm: 94.0,
        roots: [40.0, 40.0, 45.0, 43.0],
        scale: DORIAN,
        kick: "X..x......X..o..X..x..x...X.....",
        snare: "....X..o.o..X.......X..o.o..X..x",
        hat: "x.x.x.x.x.x.x.xxx.x.x.x.x.x.x.x.",
        green_voice: Voice::Bell,
        blue_voice: Voice::Lead,
        green_tune: &[7, 9, 11, 9, 7, 6, 4, 7, 9, 13, 11, 9],
        blue_tune: &[7, 8, 9, 11, 9, 7, 6, 7, 4],
        swing: 0.22,
        effects: [Effect::Delay, Effect::Wah],
        sections: SECTIONS,
    }
}

fn overpass() -> Tune {
    const BASS: &str = "..x...x...x...x...x...x...x.x.x.";
    const RUN: &str = "X.x.xxx.X.x.xxx.X.x.xxx.X.X.xxxx";
    const HOOK: &str = "X---x---X-x-X-------X---x-x-X---";
    const HITS: &str = "X...........X...X...........X.X.";
    const SECTIONS: &[Section] = &[
        Section { bars: 4, drums: Drums::Light, green: "X...X...X...X...X...X...X.X.X.X.", ..REST },
        Section {
            bass: BASS,
            green: RUN,
            red: "............X...............X...",
            fill: "X...X...X...X...ssssssssssssssss",
            ..REST
        },
        Section {
            bass: BASS,
            blue: HOOK,
            red: HITS,
            green: "",
            fill: "X.X.X.X.........ssssssssssss....",
            fader: "CCCCRRRRCCCCRRRR",
            ..REST
        },
        Section {
            bass: BASS,
            green: RUN,
            blue: HOOK,
            red: "",
            fill: "X.X.X.X.X.X.X.X.ffffffffffff....",
            fader: "LLCCRRCCLLCCRRCC",
            ..REST
        },
        Section {
            drums: Drums::Light,
            bass: "X---------------X---------------",
            blue: "X---------------X-------X-------",
            green: "",
            red: "",
            fill: "................X.X.X.X.XXXX....",
            effects: true,
            ..REST
        },
        Section {
            bass: BASS,
            green: "XxxxX.x.XxxxX.x.XxxxX.x.XxxxXxxx",
            red: HITS,
            fill: "X...X...X...X...ssssssssssssssss",
            fader: "LLLLLLLLCCCCCCCC",
            ..REST
        },
        Section {
            bass: BASS,
            green: RUN,
            blue: "X-x-X---X-x-X---X-x-X-x-X-x-x-x-",
            red: HITS,
            fill: "X.X.X.X.X.X.X.X.ssssssssssssssss",
            fader: "LCRCLCRCLLRRLRLR",
            ..REST
        },
        Section {
            bass: BASS,
            green: "XxxxX.x.XxxxX.x.XxxxXxxxXxxxXxxx",
            blue: HOOK,
            red: "",
            fill: "X...X...X...X...X.X.X.X.XXXX....",
            fader: "CCCCCCCCLLRRLLRR",
            ..REST
        },
        Section {
            bars: 4,
            drums: Drums::Light,
            bass: "X---------------X---------------",
            green: "X...X...X.X.X...X...............",
            blue: "................X-----------....",
            ..REST
        },
    ];
    Tune {
        id: "overpass-vs-glass-arcade",
        tracks: [("Overpass", ARTIST), ("Glass Arcade", ARTIST)],
        genre: "Electro",
        bpm: 138.0,
        roots: [42.0, 38.0, 45.0, 40.0],
        scale: MINOR,
        kick: "X...X...X...X...",
        snare: "....X.......X...",
        hat: "o.X.o.X.o.X.oxXx",
        green_voice: Voice::Pluck,
        blue_voice: Voice::Lead,
        green_tune: &[0, 4, 7, 4, 9, 7, 4, 2, 0, 4, 7, 11, 9, 7, 6, 4],
        blue_tune: &[7, 9, 11, 9, 7, 6, 4, 6, 7, 11, 12, 11],
        swing: 0.0,
        effects: [Effect::BeatRollAdvance, Effect::Flanger],
        sections: SECTIONS,
    }
}
