//! Parses a directory of Touhou 07 `T7RP` replay files with the pure-Rust
//! replay format implementation and reports errors and summary statistics.
//!
//! Usage: `cargo run --release --example replay_audit -- <replay-dir>`

use std::path::Path;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let dir = args
        .next()
        .ok_or_else(|| "usage: replay_audit <replay-dir> [--dump]".to_owned())?;
    let flag = args.next();
    let dump = flag.as_deref() == Some("--dump");
    let versions = flag.as_deref() == Some("--versions");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("read_dir {dir}: {e}"))? {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("rpy"))
        {
            files.push(path);
        }
    }
    files.sort();
    let mut ok = 0usize;
    let mut fail = 0usize;
    for path in files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("<replay>");
        match audit_replay(&path, dump, versions) {
            Ok(summary) => {
                ok += 1;
                println!("OK   {name}: {summary}");
            }
            Err(error) => {
                fail += 1;
                println!("FAIL {name}: {error}");
            }
        }
    }
    println!("parsed {ok} replay(s), {fail} failure(s)");
    if fail == 0 {
        Ok(())
    } else {
        Err(format!("{fail} replay(s) failed to parse"))
    }
}

fn audit_replay(path: &Path, dump: bool, versions: bool) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read: {e}"))?;
    let bundle = th07::replay::parse_replay(&bytes)?;
    let stages = bundle.stages.iter().flatten().count();
    let inputs: usize = bundle
        .stages
        .iter()
        .flatten()
        .map(|stage| stage.inputs.len())
        .sum();
    let fps: usize = bundle.stages.iter().flatten().map(|stage| stage.fps.len()).sum();
    if versions {
        let mut exe_ver = [0u8; 6];
        exe_ver[0..4].copy_from_slice(&bundle.data.replay_str);
        exe_ver[4..6].copy_from_slice(&bundle.data.unk_90.to_le_bytes());
        let exe_ver_str: String = exe_ver
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as char)
            .collect();
        return Ok(format!(
            "ver=0x{:04x} maj=0x{:04x} min=0x{:02x} exe_ver={:?} exe_sz=0x{:x} exe_ck=0x{:08x} shot_slow={} fx={} fskip={} slow_r={:.2}",
            bundle.header.version,
            bundle.data.major_version,
            bundle.data.minor_version as u8,
            exe_ver_str,
            bundle.data.exe_size as u32,
            bundle.data.exe_checksum as u32,
            bundle.data.cfg.shot_slow,
            bundle.data.cfg.effect_quality,
            bundle.data.cfg.frameskip_config,
            bundle.data.slowdown_rate,
        ));
    }
    if dump {
        for (slot, stage) in bundle.stages.iter().enumerate() {
            if let Some(stage) = stage {
                let head: Vec<_> = stage
                    .inputs
                    .iter()
                    .take(8)
                    .map(|input| (input.frame_num, input.input_key))
                    .collect();
                let tail: Vec<_> = stage
                    .inputs
                    .iter()
                    .rev()
                    .take(4)
                    .rev()
                    .map(|input| (input.frame_num, input.input_key))
                    .collect();
                println!(
                    "  slot {slot}: score={} rng={} lives={} bombs={} power={} inputs={} head={head:?} tail={tail:?}",
                    stage.score,
                    stage.stage_rng_seed as u16,
                    stage.lives_remaining,
                    stage.bombs_remaining,
                    stage.current_power,
                    stage.inputs.len()
                );
            }
        }
    }
    Ok(format!(
        "diff={} shot={} score={} stages={stages} inputs={inputs} fps_bytes={fps}",
        bundle.data.difficulty, bundle.data.shot_type, bundle.data.score
    ))
}
