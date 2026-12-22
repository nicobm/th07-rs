//! Inspects a single `.anm` file inside `Th07.dat` and reports its sprites,
//! scripts, and embedded THTX texture dimensions.

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().expect("usage: check_anm <DIR> <ANM_NAME>"));
    let name = args.next().expect("usage: check_anm <DIR> <ANM_NAME>");

    let idx = th07::assets::AssetIndex::scan(&dir);
    let dat = idx.th07_dat.expect("Th07.dat not found");
    let arc = th07::archive::Pbg4Archive::open(&dat).expect("open PBG4");
    let raw = arc.read_entry(&name).expect("read ANM entry");
    let anm = th07::spriteengine::AnmFile::parse(&raw).expect("parse ANM");

    println!("{name}: {} entries", anm.entries.len());
    for (i, e) in anm.entries.iter().enumerate() {
        println!(
            "  [{i}] name={:?} {}x{} fmt={} sprites={} scripts={} embedded_thtx={}",
            e.name,
            e.width,
            e.height,
            e.format,
            e.sprites.len(),
            e.scripts.len(),
            e.embedded_texture
                .as_ref()
                .map(|t| format!("{}x{}", t.width, t.height))
                .unwrap_or_else(|| "none".to_owned())
        );
        if std::env::args().any(|a| a == "--sprites") {
            for sp in &e.sprites {
                println!(
                    "      sp {:3}: ({:5.1}, {:5.1}) {:4.1}x{:4.1}",
                    sp.id, sp.x, sp.y, sp.width, sp.height
                );
            }
        }
    }
}
