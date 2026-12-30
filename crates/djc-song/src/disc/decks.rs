//! The power decks that sets of the second game give away.
use super::campaign::parse;
use super::field;
use super::image::Image;
use anyhow::Result;
use djc_core::Power;
use std::collections::HashMap;

/// A power deck, and the set that has to be finished for it, or won.
#[derive(Clone, Debug, PartialEq)]
pub struct PowerDeck {
    pub power: Power,
    pub set: String,
}

/// All of them by their name in the files, in capitals.
pub(super) fn powers(image: &mut Image) -> HashMap<String, Power> {
    let mut powers = HashMap::new();
    for name in image.folders("FAR/DECKS") {
        let path = format!("FAR/DECKS/{name}/DJLIST.XML");
        // Not every folder has one.
        if image.get(&path).is_none() {
            continue;
        }
        match image.text(&path).and_then(|xml| power(&xml)) {
            Ok(found) => powers.extend(found),
            Err(e) => log::warn!("{path}: {e:#}"),
        }
    }
    powers
}

/// Nothing for a deck that only looks different.
fn power(xml: &str) -> Result<Option<(String, Power)>> {
    let document = parse(xml)?;
    let Some(deck) = document.root_element().children().find(|n| n.has_tag_name("Deck")) else { return Ok(None) };
    let power = match field(deck, "PowerDeckType") {
        "TapMaster" => Power::TapMaster,
        "ScratchMaster" => Power::ScratchMaster,
        "Rewind" => Power::Rewind,
        "Euphoria" => Power::Euphoria,
        "Multiplier" => Power::Multiplier,
        "Hyperdeck" => Power::Hyperdeck,
        _ => return Ok(None),
    };
    Ok(Some((field(deck, "IDTag").to_ascii_uppercase(), power)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_decks_with_a_power_count() {
        let xml = |kind: &str| format!("<DJList><Deck><IDTag>Decks_07</IDTag>{kind}</Deck></DJList>");
        let tap = xml("<PowerDeckType>TapMaster</PowerDeckType>");
        assert_eq!(power(&tap).unwrap(), Some(("DECKS_07".into(), Power::TapMaster)));
        assert_eq!(power(&xml("")).unwrap(), None);
        assert_eq!(power("<DJList><DJ/></DJList>").unwrap(), None);
        assert!(power("<oops").is_err());
    }
}
