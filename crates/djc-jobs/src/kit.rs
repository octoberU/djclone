//! Which files the tools need on which graphics card. The list is made by `tools/tool_list.py`.

use crate::fetch::File;
use djc_platform::Chip;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The versions of the tools for a kind of graphics card. All of them use the same models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kit {
    Rtx50,
    /// GTX 16 to RTX 40.
    Rtx,
    /// GTX 900 and 10, which current PyTorch no longer supports, and computers without a suitable card.
    Gtx,
    /// RX 7000 and 9000.
    Radeon,
    /// Older AMD, and Intel Arc.
    DirectMl,
}

#[derive(Debug, Deserialize)]
pub struct Part {
    /// Bytes on the disk when installed.
    pub unpacked: u64,
    pub files: Vec<File>,
}

impl Part {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

pub type Parts = HashMap<String, Part>;

pub fn parts() -> &'static Parts {
    static PARTS: OnceLock<Parts> = OnceLock::new();
    PARTS.get_or_init(|| serde_json::from_str(include_str!("../tools.json")).expect("a test reads this file"))
}

impl Kit {
    pub const ALL: [Kit; 5] = [Kit::Rtx50, Kit::Rtx, Kit::Gtx, Kit::Radeon, Kit::DirectMl];

    pub fn name(self) -> &'static str {
        match self {
            Kit::Rtx50 => "Nvidia RTX 50",
            Kit::Rtx => "Nvidia GTX 16 to RTX 40",
            Kit::Gtx => "Older Nvidia, or no graphics card",
            Kit::Radeon => "AMD RX 7000 and 9000",
            Kit::DirectMl => "Older AMD, or Intel Arc",
        }
    }

    /// Whether the graphics card finds the beats. If not, the processor does, about three times slower.
    pub fn fast_beats(self) -> bool {
        matches!(self, Kit::Rtx50 | Kit::Rtx)
    }

    pub(crate) fn uvr(self) -> &'static str {
        match self {
            Kit::Rtx50 => "stems-rtx50",
            Kit::Rtx | Kit::Gtx => "stems-nvidia",
            Kit::Radeon => "stems-radeon",
            Kit::DirectMl => "stems-directml",
        }
    }

    pub(crate) fn torch(self) -> &'static str {
        if self.fast_beats() { "torch-nvidia" } else { "torch-cpu" }
    }

    /// The best one for this computer. Nvidia goes first where there are several cards.
    pub fn best() -> Self {
        static BEST: OnceLock<Kit> = OnceLock::new();
        *BEST.get_or_init(|| {
            let chips = djc_platform::graphics_chips();
            log::info!("graphics chips: {}", chips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "));
            Self::of(&chips)
        })
    }

    fn of(chips: &[Chip]) -> Self {
        let kits: Vec<Self> = chips.iter().map(Self::of_chip).collect();
        // `Gtx` also stands for no suitable card, so everything else is better.
        [Kit::Rtx50, Kit::Rtx, Kit::Radeon, Kit::DirectMl].into_iter().find(|k| kits.contains(k)).unwrap_or(Kit::Gtx)
    }

    fn of_chip(chip: &Chip) -> Self {
        let name = chip.name.to_uppercase();
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        match chip.vendor {
            // Workstation cards are called RTX 5000 too, two generations earlier.
            0x10de if has(&["GEFORCE RTX 50", "BLACKWELL"]) => Kit::Rtx50,
            0x10de if has(&["RTX", "GTX 16"]) => Kit::Rtx,
            0x1002 if has(&["RX 7", "RX 9"]) => Kit::Radeon,
            0x1002 => Kit::DirectMl,
            0x8086 if has(&["ARC"]) => Kit::DirectMl,
            _ => Kit::Gtx,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_card_gets_its_tools() {
        let chip = |name: &str| {
            let vendor = match name.split(' ').next().unwrap() {
                "NVIDIA" => 0x10de,
                "AMD" => 0x1002,
                _ => 0x8086,
            };
            Chip { name: name.into(), vendor }
        };
        for (names, kit) in [
            (&["NVIDIA GeForce RTX 5080 Laptop GPU", "AMD Radeon(TM) 890M Graphics"][..], Kit::Rtx50),
            (&["AMD Radeon(TM) Graphics", "NVIDIA GeForce RTX 4070"], Kit::Rtx),
            (&["NVIDIA RTX 5000 Ada Generation"], Kit::Rtx),
            (&["NVIDIA GeForce GTX 1660 Ti"], Kit::Rtx),
            (&["Intel(R) UHD Graphics 630", "NVIDIA GeForce GTX 1060 6GB"], Kit::Gtx),
            (&["AMD Radeon RX 7900 XTX"], Kit::Radeon),
            (&["AMD Radeon RX 9070 XT", "AMD Radeon(TM) Graphics"], Kit::Radeon),
            (&["AMD Radeon RX 6700 XT"], Kit::DirectMl),
            (&["AMD Radeon RX 580 Series"], Kit::DirectMl),
            (&["Intel(R) Arc(TM) A770 Graphics"], Kit::DirectMl),
            (&["Intel(R) UHD Graphics 770"], Kit::Gtx),
            (&[], Kit::Gtx),
        ] {
            assert_eq!(Kit::of(&names.iter().map(|n| chip(n)).collect::<Vec<_>>()), kit, "{names:?}");
        }
    }

    #[test]
    fn the_list_of_files_is_complete() {
        let parts = parts();
        for kit in Kit::ALL {
            for name in ["demucs", "beats", kit.uvr(), kit.torch()] {
                let part = &parts[name];
                assert!(!part.files.is_empty() && part.unpacked >= part.size(), "{name}");
                for f in &part.files {
                    assert!(f.url.starts_with("https://") && f.sha256.len() == 64 && f.size > 0, "{}", f.name);
                    // Names become files, and folders are joined to ours.
                    assert!(!f.name.contains(['/', '\\', ':']), "{}", f.name);
                    assert!(f.to.as_deref().is_none_or(|t| !t.contains("..") && !t.contains(':')), "{}", f.name);
                    assert_eq!(f.to.is_none(), name.starts_with("stems-"), "{}", f.name);
                }
            }
            assert!(parts[kit.uvr()].files[0].name.ends_with(".exe"));
        }
    }
}
