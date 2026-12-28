//! `th07` CLI and game launcher for Touhou 07 (`東方妖々夢　～ Perfect Cherry Blossom.`).

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;
use std::process::ExitCode;

fn print_usage() {
    println!(
        "th07-rs — Pure-Rust Wayland/Vulkan/OpenGL port of {}\n\
         \n\
         USAGE:\n\
           th07 [--assets <DIR>]              Launch the game\n\
           th07 install <DIR_OR_ZIP>          Verify & install assets + .desktop to ~/.local\n\
           th07 verify <DIR_OR_ZIP>           Check Th07.dat/Thbgm.dat hashes & BGM tracks\n\
           th07 --version                     Show version and build commit\n\
           th07 --help                        Show this help message",
        th07::app::WINDOW_TITLE
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cli_assets: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" | "help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" | "version" => {
                println!("{}", th07::version::label());
                return ExitCode::SUCCESS;
            }
            "verify" => {
                let Some(path) = args.get(i + 1) else {
                    eprintln!("Usage: th07 verify <DIR|ZIP>");
                    return ExitCode::from(2);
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
                    return ExitCode::from(2);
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
                    return ExitCode::from(2);
                };
                cli_assets = Some(PathBuf::from(path));
                i += 2;
                continue;
            }
            other if other.starts_with("--assets=") => {
                let value = &other["--assets=".len()..];
                if value.is_empty() {
                    eprintln!("--assets requires a directory path");
                    return ExitCode::from(2);
                }
                cli_assets = Some(PathBuf::from(value));
                i += 1;
                continue;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                print_usage();
                return ExitCode::from(2);
            }
        }
    }

    let Some(index) = th07::assets::discover_assets(cli_assets.as_deref()) else {
        th07::installer::print_missing_assets_help();
        return ExitCode::from(2);
    };

    if let Err(e) = th07::assets::init_assets(index) {
        eprintln!("Failed to open Touhou 07 assets: {e}");
        return ExitCode::FAILURE;
    }

    if let Err(e) = th07::app::run_game_loop() {
        eprintln!("Runtime error: {e}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
