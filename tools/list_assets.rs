//! Lists every entry inside `Th07.dat` (PBG4) and every track in `thbgm.fmt`.

use std::path::PathBuf;

fn main() {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let idx = th07::assets::AssetIndex::scan(&dir);
    let dat = idx
        .th07_dat
        .as_ref()
        .expect("Th07.dat not found in specified directory");
    let arc = th07::archive::Pbg4Archive::open(dat).expect("open PBG4");

    println!(
        "Archive: {} ({} entries, table offset 0x{:x})",
        dat.display(),
        arc.entries().len(),
        arc.header_offset()
    );
    for e in arc.entries() {
        println!(
            "  {:28} offset=0x{:08x} comp={:8} raw={:8}",
            e.filename, e.data_offset, e.compressed_size, e.decompressed_size
        );
    }

    if let Ok(fmt) = arc.read_entry("thbgm.fmt") {
        let tracks = th07::sound::ThBgmFormat::parse_table(&fmt);
        println!("\nthbgm.fmt ({} tracks):", tracks.len());
        for t in tracks {
            println!(
                "  {:16} off=0x{:08x} intro={:8} total={:8} {}Hz {}ch",
                t.name, t.start_offset, t.intro_length, t.total_length, t.sample_rate, t.channels
            );
        }
    }
}
