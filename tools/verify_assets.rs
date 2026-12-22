//! Decompresses and parses every `.anm`, `.std`, `.ecl`, `.msg`, and `thbgm.fmt`
//! inside `Th07.dat` to verify 100% compatibility with real game files.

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

    let mut total = 0usize;
    let mut anm_ok = 0usize;
    let mut std_ok = 0usize;
    let mut ecl_ok = 0usize;
    let mut msg_ok = 0usize;
    let mut bgm_tracks = 0usize;
    let mut bgm_playable = 0usize;

    for e in arc.entries() {
        let data = match arc.read_entry(&e.filename) {
            Ok(d) => d,
            Err(err) => {
                eprintln!("failed to decompress {}: {err}", e.filename);
                std::process::exit(1);
            }
        };
        total += 1;
        let lower = e.filename.to_ascii_lowercase();
        if lower.ends_with(".anm") {
            let parsed = match th07::spriteengine::AnmFile::parse(&data) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("failed to parse {}: {err}", e.filename);
                    std::process::exit(1);
                }
            };
            assert!(!parsed.entries.is_empty(), "empty ANM {}", e.filename);
            anm_ok += 1;
        } else if lower.ends_with(".std") {
            let parsed = match th07::player::StdFile::parse(&data) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("failed to parse {}: {err}", e.filename);
                    std::process::exit(1);
                }
            };
            assert!(!parsed.objects.is_empty(), "empty STD {}", e.filename);
            std_ok += 1;
        } else if lower.ends_with(".ecl") {
            let parsed = match th07::enemyscript::EclFile::parse(&data) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("failed to parse {}: {err}", e.filename);
                    std::process::exit(1);
                }
            };
            assert!(parsed.sub_count > 0, "empty ECL {}", e.filename);
            ecl_ok += 1;
        } else if lower.ends_with(".msg") || (lower.starts_with("msg") && lower.ends_with(".dat")) {
            let parsed = match th07::gui::msg_parser::MsgFile::parse(&data) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("failed to parse {}: {err}", e.filename);
                    std::process::exit(1);
                }
            };
            assert!(!parsed.scripts.is_empty(), "empty MSG {}", e.filename);
            msg_ok += 1;
        } else if lower == "thbgm.fmt" {
            let tracks = th07::sound::ThBgmFormat::parse_table(&data);
            bgm_tracks = tracks.len();
            if let Some(bgm) = idx.thbgm_dat.as_ref()
                && let Ok(meta) = std::fs::metadata(bgm) {
                    let size = meta.len();
                    bgm_playable = tracks
                        .iter()
                        .filter(|t| {
                            u64::from(t.start_offset).saturating_add(u64::from(t.total_length))
                                <= size
                                && t.total_length > 0
                        })
                        .count();
                }
        }
    }

    println!("Verified {total} PBG4 entries from {}:", dat.display());
    println!("  ANM files parsed: {anm_ok}");
    println!("  STD files parsed: {std_ok}");
    println!("  ECL files parsed: {ecl_ok}");
    println!("  MSG files parsed: {msg_ok}");
    if idx.thbgm_dat.is_some() {
        println!("  BGM tracks found: {bgm_tracks} ({bgm_playable} playable in Thbgm.dat)");
    } else {
        println!("  BGM tracks found: {bgm_tracks} (Thbgm.dat not found)");
    }
}
