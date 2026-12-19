//! `th07` CLI and game launcher for Touhou 07 (`東方妖々夢 ～ Perfect Cherry Blossom`).

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;
use std::process::ExitCode;

fn print_usage() {
    println!(
        "th07-rs — Pure-Rust Touhou 07 (東方妖々夢 ～ Perfect Cherry Blossom v1.00b)\n\
         \n\
         Usage:\n\
           th07                         Launch game using installed/discovered assets\n\
           th07 --assets <DIR>          Launch game using assets in <DIR>\n\
           th07 verify <DIR|ZIP>        Verify Th07.dat / Thbgm.dat SHA-256 checksums\n\
           th07 install <DIR|ZIP>       Install binary, assets, icon & desktop entry to ~/.local\n\
           th07 --help                  Show this help"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cli_assets: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            "verify" => {
                let Some(path) = args.get(i + 1) else {
                    eprintln!("Usage: th07 verify <DIR|ZIP>");
                    return ExitCode::FAILURE;
                };
                return match th07::installer::verify_command(std::path::Path::new(path)) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("Error: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "install" => {
                let Some(path) = args.get(i + 1) else {
                    eprintln!("Usage: th07 install <DIR|ZIP>");
                    return ExitCode::FAILURE;
                };
                return match th07::installer::install_command(std::path::Path::new(path)) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("Error: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--assets" => {
                let Some(path) = args.get(i + 1) else {
                    eprintln!("--assets requires a directory path");
                    return ExitCode::FAILURE;
                };
                cli_assets = Some(PathBuf::from(path));
                i += 2;
                continue;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                print_usage();
                return ExitCode::FAILURE;
            }
        }
    }

    let Some(index) = th07::assets::discover_assets(cli_assets.as_deref()) else {
        th07::installer::print_missing_assets_help();
        return ExitCode::FAILURE;
    };

    if let Err(e) = th07::assets::init_assets(index) {
        eprintln!("Failed to open Touhou 07 assets: {e}");
        return ExitCode::FAILURE;
    }

    if let Err(e) = th07::system::run_game_loop() {
        eprintln!("Runtime error: {e}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
