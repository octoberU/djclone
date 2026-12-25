//! Exports song folders without the editor: `cargo run --release -p djc-mix --example export -- OUT SONG...`

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1).map(std::path::PathBuf::from);
    let out = args.next().ok_or_else(|| anyhow::anyhow!("which folder should the zip files go to?"))?;
    for song in args {
        println!("{}", djc_mix::export(&song, &out)?.display());
    }
    Ok(())
}
