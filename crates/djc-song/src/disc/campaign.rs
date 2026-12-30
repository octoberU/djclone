//! The campaigns of both games: which mixes make up a set, who the opponents are, and how many stars open what.
use super::decks::{self, PowerDeck};
use super::field;
use super::image::{Image, be};
use crate::Song;
use anyhow::{Context, Result, ensure};
use djc_core::Power;
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::io::Read;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Campaign {
    /// 1 or 2.
    pub game: u8,
    pub clubs: Vec<Club>,
    /// In the order of the sets that give them.
    pub decks: Vec<PowerDeck>,
}

/// A place with several sets. The first game has only one, without a name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Club {
    pub name: String,
    /// Stars that open it.
    pub needs: u32,
    pub sets: Vec<Set>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    /// Stays the same, to save progress with.
    pub id: String,
    pub name: String,
    pub needs: u32,
    pub kind: SetKind,
    /// Ids of songs.
    pub mixes: Vec<String>,
    /// Name of the other player in a battle.
    pub opponent: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetKind {
    Mixes,
    /// Goes on from one mix to the next.
    Megamix,
    /// Both play the whole mix.
    CheckpointBattle,
    /// A mix made for two, in which the players take turns.
    DjBattle,
}

impl SetKind {
    pub fn battle(self) -> bool {
        matches!(self, Self::CheckpointBattle | Self::DjBattle)
    }
}

impl Campaign {
    pub fn name(&self) -> &'static str {
        if self.game == 2 { "DJ Hero 2" } else { "DJ Hero" }
    }
    pub fn id(&self) -> &'static str {
        if self.game == 2 { "djh2" } else { "djh1" }
    }
    pub fn set(&self, id: &str) -> Option<&Set> {
        self.clubs.iter().flat_map(|c| &c.sets).find(|s| s.id == id)
    }
    /// All sets with the stars that they and their club need.
    pub fn sets(&self) -> impl Iterator<Item = (&Club, &Set, u32)> {
        self.clubs.iter().flat_map(|c| c.sets.iter().map(move |s| (c, s, c.needs.max(s.needs))))
    }
}

/// Reads the campaign of a disc whose mixes are in `songs`.
pub(super) fn read(image: &mut Image, songs: &[Song]) -> Result<Campaign> {
    let names = strings(image);
    let known: HashSet<&str> = songs.iter().map(|s| s.id.as_str()).collect();
    let mut campaign = if image.sequel() {
        let xml = image.text("XML/EMPIREMODE.XML")?;
        let powers = decks::powers(image);
        sequel(&xml, &names, &powers, |dj| opponent(image, dj, &names))?
    } else {
        first(&archived(&image.bytes("FAR/DJHERO.FAR")?, r"xml\frontend\setlisting.xml")?, &names)?
    };
    // Without all of its mixes a set could not be finished.
    for club in &mut campaign.clubs {
        club.sets.retain(|s| {
            let whole = !s.mixes.is_empty() && s.mixes.iter().all(|m| known.contains(m.as_str()));
            if !whole {
                log::warn!("leaving out the set {}: not all of its mixes are there", s.id);
            }
            whole
        });
    }
    campaign.clubs.retain(|c| !c.sets.is_empty());
    let there: HashSet<String> = campaign.sets().map(|(_, s, _)| s.id.clone()).collect();
    campaign.decks.retain(|d| there.contains(&d.set));
    ensure!(!campaign.clubs.is_empty(), "no sets");
    Ok(campaign)
}

type Names = HashMap<String, String>;

fn strings(image: &mut Image) -> Names {
    let mut all = Names::new();
    for table in ["FEM", "GAME", "TRAC", "RES"] {
        let Ok(ids) = image.text(&format!("TEXT/{table}/{table}ID.TXT")) else { continue };
        let texts = ["E", "US", "F", "FCAN"]
            .into_iter()
            .find_map(|lang| image.text(&format!("TEXT/{table}/{table}{lang}.TXT")).ok())
            .unwrap_or_default();
        let ids = ids.trim_start_matches('\u{feff}').lines().map(|s| s.trim().to_ascii_uppercase());
        all.extend(ids.zip(texts.trim_start_matches('\u{feff}').split('\0').map(|s| s.trim().to_owned())));
    }
    all
}

/// The text of an id, or something readable made of the id itself.
fn text(names: &Names, id: &str) -> String {
    let id = id.trim();
    names
        .get(&id.to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| id.trim_start_matches("STR_").trim_start_matches("DJ_").replace('_', " ").to_uppercase())
}

pub(super) fn parse(xml: &str) -> Result<roxmltree::Document<'_>> {
    Ok(roxmltree::Document::parse(xml.trim_start_matches('\u{feff}').trim())?)
}

fn child<'a, 'b>(node: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|n| n.has_tag_name(tag))
}

/// Stars in an attribute of `<InitiallyLocked>`. Without that, it is open from the start.
fn needs(node: Node, attribute: &str) -> u32 {
    child(node, "InitiallyLocked").and_then(|n| n.attribute(attribute)).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// Song ids of tracks, which begin with their folder.
fn mixes(set: Node, game: u8) -> Vec<String> {
    let tracks = set.descendants().filter(|n| n.has_tag_name("Track") || n.has_tag_name("BonusTrack"));
    // Rewards are listed as tracks too.
    let tracks = tracks.filter(|n| !n.ancestors().any(|a| a.has_tag_name("Unlocks")));
    let number = tracks.filter_map(|n| {
        let digits = n.text()?.trim().strip_prefix("DJH")?;
        Some(digits.chars().take_while(char::is_ascii_digit).collect::<String>())
    });
    number.filter(|n| !n.is_empty()).map(|n| format!("djh{game}-{n}")).collect()
}

fn first(xml: &str, names: &Names) -> Result<Campaign> {
    let document = parse(xml)?;
    let sets = document.root_element().children().filter(|n| n.has_tag_name("Setlist"));
    let sets = sets.filter(|n| !field(*n, "Name").to_ascii_uppercase().contains("TUTORIAL"));
    let sets = sets.map(|n| Set {
        id: field(n, "Name").to_owned(),
        name: text(names, field(n, "Name")),
        needs: needs(n, "unlockstars"),
        kind: SetKind::Mixes,
        mixes: mixes(n, 1),
        opponent: None,
    });
    let mut sets: Vec<Set> = sets.collect();
    // The file has them in no particular order.
    sets.sort_by_key(|s| s.needs);
    Ok(Campaign { game: 1, clubs: vec![Club { sets, ..Default::default() }], decks: vec![] })
}

fn sequel(
    xml: &str,
    names: &Names,
    powers: &HashMap<String, Power>,
    mut opponent: impl FnMut(&str) -> String,
) -> Result<Campaign> {
    let document = parse(xml)?;
    let (mut clubs, mut decks) = (vec![], vec![]);
    for club in document.root_element().children().filter(|n| n.has_tag_name("Club")) {
        let venue = field(club, "Venue");
        let lists = child(club, "Setlists").into_iter().flat_map(|n| n.children());
        let sets = lists.filter(|n| n.has_tag_name("Setlist")).map(|n| {
            let kind = match field(n, "Type") {
                "Checkpoint" => SetKind::CheckpointBattle,
                "CustomBattle" => SetKind::DjBattle,
                _ if n.attribute("megamix") == Some("yes") => SetKind::Megamix,
                _ => SetKind::Mixes,
            };
            Set {
                id: format!("{venue}/{}", field(n, "IDTag")),
                name: text(names, field(n, "Name")),
                needs: needs(n, "unlockthreshold"),
                kind,
                mixes: mixes(n, 2),
                opponent: kind.battle().then(|| opponent(field(n, "OpponentDJ"))),
            }
        });
        let open = needs(club, "unlockthreshold");
        clubs.push(Club { name: text(names, &format!("STR_{venue}")), needs: open, sets: sets.collect() });
        for challenge in club.descendants().filter(|n| n.has_tag_name("Challenge")) {
            let Some(set) = challenge.parent() else { continue };
            let gifts = child(challenge, "Unlocks").into_iter().flat_map(|n| n.children());
            let tags = gifts.filter(|n| n.has_tag_name("Deck")).filter_map(|n| n.attribute("idtag"));
            let powers = tags.filter_map(|tag| powers.get(&tag.trim().to_ascii_uppercase()));
            decks.extend(powers.map(|&power| PowerDeck { power, set: format!("{venue}/{}", field(set, "IDTag")) }));
        }
    }
    Ok(Campaign { game: 2, clubs, decks })
}

fn opponent(image: &mut Image, dj: &str, names: &Names) -> String {
    let folder = dj.strip_prefix("DJ_").unwrap_or(dj);
    let name = image.text(&format!("FAR/DJS/{folder}/DJLIST.XML")).ok().and_then(|xml| {
        let document = parse(&xml).ok()?;
        let id = document.descendants().find(|n| n.text().is_some_and(|t| t.trim().starts_with("STR_DJ_")))?;
        names.get(&id.text()?.trim().to_ascii_uppercase()).cloned()
    });
    name.filter(|n| !n.is_empty()).unwrap_or_else(|| text(names, dj))
}

/// A file out of an FSAR archive: a header of 32 bytes, then a name and where it is for each file.
fn archived(archive: &[u8], name: &str) -> Result<String> {
    const LIMIT: u64 = 4 << 20;
    ensure!(archive.len() >= 32 && archive.starts_with(b"FSAR"), "unknown archive");
    let (base, count) = (be(&archive[8..]) as usize, be(&archive[12..]) as usize);
    let entries = archive[32..].as_chunks::<288>().0.iter().take(count);
    let mut entries = entries.map(|e| (e.split(|&b| b == 0).next().unwrap_or_default(), &e[256..]));
    let entry = entries.find(|e| e.0.eq_ignore_ascii_case(name.as_bytes())).with_context(|| format!("no {name}"))?.1;
    let number = |i: usize| u64::from_be_bytes(entry[i..i + 8].try_into().expect("eight bytes")) as usize;
    let (packed, offset) = (number(8), number(16));
    let start = base.checked_add(offset).context("damaged archive")?;
    let bytes = start.checked_add(packed).and_then(|end| archive.get(start..end)).context("damaged archive")?;
    let mut out = vec![];
    if be(&entry[24..]) == 2 {
        flate2::read::ZlibDecoder::new(bytes).take(LIMIT).read_to_end(&mut out)?;
    } else {
        out.extend(bytes);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        [("STR_ONE", "One"), ("STR_BATTLE", "Clash"), ("STR_CLUB1", "Club One")]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .into()
    }

    #[test]
    fn sets_of_the_first_game_come_in_the_order_they_open() {
        let xml = r#"<SetListing>
<Setlist><Name>STR_LATE_SET</Name><InitiallyLocked unlockstars="40"/><Tracks><Track>DJH017 A vs B</Track>
<BonusTrack>DJH020 C</BonusTrack></Tracks><Unlocks><Track>DJH099 X</Track></Unlocks></Setlist>
<Setlist><Name>STR_Tutorial_1</Name><Tracks><Track>DJH001 T</Track></Tracks></Setlist>
<Setlist><Name>STR_ONE</Name><Tracks><Track>DJH003 D</Track></Tracks></Setlist></SetListing>"#;
        let c = first(xml, &names()).unwrap();
        let sets: Vec<_> = c.sets().map(|(_, s, n)| (s.name.as_str(), n, s.mixes.join(" "))).collect();
        assert_eq!(sets, [("One", 0, "djh1-003".into()), ("LATE SET", 40, "djh1-017 djh1-020".into())]);
    }

    #[test]
    fn clubs_of_the_second_game_have_battles_and_megamixes() {
        let xml = r#"<Empire><Club><Venue>Club1</Venue><InitiallyLocked unlockcriteria="empire_stars" unlockthreshold="30"/>
<Setlists><Setlist megamix="yes"><IDTag>a</IDTag><Name>STR_ONE</Name><Tracks><Track>DJH2001</Track><Track>DJH2002</Track>
</Tracks></Setlist><Setlist><IDTag>b</IDTag><Name>STR_BATTLE</Name><OpponentDJ>DJ_Foe</OpponentDJ>
<Type>CustomBattle</Type><InitiallyLocked unlockcriteria="empire_stars" unlockthreshold="50"/>
<Tracks><Track>DJH2003</Track></Tracks><Challenge><Unlocks><Track>DJH2001</Track>
<Deck idtag="Decks_07"/><Deck idtag="Decks_01"/></Unlocks></Challenge>
</Setlist></Setlists></Club></Empire>"#;
        let powers = [("DECKS_07".to_owned(), Power::Rewind)].into();
        let c = sequel(xml, &names(), &powers, |dj| dj.to_lowercase()).unwrap();
        assert_eq!(c.decks, [PowerDeck { power: Power::Rewind, set: "Club1/b".into() }]);
        assert_eq!((c.clubs[0].name.as_str(), c.clubs[0].needs), ("Club One", 30));
        let sets: Vec<_> = c.sets().map(|(_, s, n)| (s.id.as_str(), s.kind, n, s.mixes.len())).collect();
        assert_eq!(sets, [("Club1/a", SetKind::Megamix, 30, 2), ("Club1/b", SetKind::DjBattle, 50, 1)]);
        assert_eq!(c.clubs[0].sets[1].opponent.as_deref(), Some("dj_foe"));
    }

    #[test]
    fn files_come_out_of_an_archive_and_damage_is_noticed() {
        use std::io::Write;
        let mut zip = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
        zip.write_all(b"<SetListing/>").unwrap();
        let packed = zip.finish().unwrap();
        let mut file = b"FSAR".to_vec();
        [2u32, 320, 1, 0, 0, 0, 0].iter().for_each(|v| file.extend(v.to_be_bytes()));
        let mut name = br"XML\list.xml".to_vec();
        name.resize(256, 0);
        file.extend(name);
        [13u64, packed.len() as u64, 0].iter().for_each(|v| file.extend(v.to_be_bytes()));
        file.extend([0, 0, 0, 2, 0, 0, 0, 0]);
        file.extend(&packed);
        assert_eq!(archived(&file, r"xml\list.xml").unwrap(), "<SetListing/>");
        assert!(archived(&file, "other").is_err());
        assert!(archived(&file[..file.len() - 9], r"xml\list.xml").is_err());
        file[32 + 256 + 16] = 0xff;
        assert!(archived(&file, r"xml\list.xml").is_err());
    }
}
