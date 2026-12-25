//! Embeds the icon and the version information. Writes the `.res` file itself, so no resource compiler is needed.

use std::path::Path;

const ICON: &str = "windows/icon.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DJC_BUILD");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let icon = std::fs::read(ICON).expect("the icon is part of the project");
    // With the date of the build, from `djc-tools dist`.
    let version = std::env::var("DJC_BUILD").or_else(|_| std::env::var("CARGO_PKG_VERSION")).unwrap();
    let file = Path::new(&std::env::var("OUT_DIR").unwrap()).join("game.res");
    std::fs::write(&file, resources(&icon, &version)).expect("the build folder can be written to");
    // The linker accepts compiled resources directly.
    println!("cargo:rustc-link-arg-bins={}", file.display());
}

fn resources(icon: &[u8], version: &str) -> Vec<u8> {
    let number = |at: usize, n: usize| icon[at..at + n].iter().rev().fold(0, |v, &b| v << 8 | b as usize);
    let count = number(4, 2);
    // A 32-bit `.res` file starts with an empty entry.
    let mut out = vec![];
    entry(&mut out, 0, 0, &[]);
    let mut group = icon[..6].to_vec();
    for i in 0..count {
        let at = 6 + 16 * i;
        let (size, from) = (number(at + 8, 4), number(at + 12, 4));
        entry(&mut out, 3, i as u16 + 1, &icon[from..from + size]);
        group.extend(&icon[at..at + 12]);
        group.extend((i as u16 + 1).to_le_bytes());
    }
    entry(&mut out, 14, 1, &group);
    entry(&mut out, 16, 1, &version_info(version));
    out
}

/// One resource. `kind` is the Windows resource type: 3 icon, 14 icon group, 16 version.
fn entry(out: &mut Vec<u8>, kind: u16, number: u16, data: &[u8]) {
    const ENGLISH: u16 = 0x409;
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for v in [0xffff, kind, 0xffff, number, 0, 0, 0, if kind == 0 { 0 } else { ENGLISH }, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(data);
    pad(out);
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// A block of a version resource: its size, size of the value, whether that is text, name, value and nested blocks.
fn block(name: &str, text: bool, value: &[u8], inner: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0; 2];
    let length = if text { value.len() / 2 } else { value.len() };
    b.extend((length as u16).to_le_bytes());
    b.extend((text as u16).to_le_bytes());
    b.extend(wide(name));
    pad(&mut b);
    b.extend(value);
    for i in inner {
        pad(&mut b);
        b.extend(i);
    }
    let size = b.len() as u16;
    b[..2].copy_from_slice(&size.to_le_bytes());
    b
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn version_info(version: &str) -> Vec<u8> {
    let parts: Vec<u32> = version.split([' ', '.']).map(|p| p.parse().unwrap_or(0)).chain([0; 4]).take(4).collect();
    let (high, low) = (parts[0] << 16 | parts[1], parts[2] << 16 | parts[3]);
    // Signature, layout version, file and product version, then flags for a program on 32 and 64-bit Windows.
    let fixed: Vec<u8> = [0xfeef_04bd, 0x1_0000, high, low, high, low, 0x3f, 0, 0x4_0004, 1, 0, 0, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let strings = [
        ("FileDescription", "DJ Clone"),
        ("FileVersion", version),
        ("OriginalFilename", "DJ Clone.exe"),
        ("ProductName", "DJ Clone"),
        ("ProductVersion", version),
    ];
    let strings: Vec<_> = strings.iter().map(|(k, v)| block(k, true, &wide(v), &[])).collect();
    // US English in Unicode.
    let table = block("040904b0", true, &[], &strings);
    let translation = block("Translation", false, &[0x09, 0x04, 0xb0, 0x04], &[]);
    block(
        "VS_VERSION_INFO",
        false,
        &fixed,
        &[block("StringFileInfo", true, &[], &[table]), block("VarFileInfo", true, &[], &[translation])],
    )
}
