//! Pure-Rust build-time check for Linux runtime shared libraries.
//!
//! `th07-rs` needs zero C `-devel` packages to compile, and audio uses
//! pure-Rust `oxisound-pulse` (zero C audio libraries). Running the binary on
//! Wayland only needs standard desktop runtime libraries (`libxkbcommon`,
//! `libwayland-client`, and Vulkan or EGL/Mesa Zink). This script detects
//! missing runtime libraries and prints a distro-specific install hint via
//! `cargo::warning` without ever failing the build (so building inside a
//! minimal container/toolbox or cross-building always succeeds).

use std::path::Path;

fn main() {
    println!("cargo::rerun-if-env-changed=LD_LIBRARY_PATH");
    println!("cargo::rerun-if-changed=/etc/os-release");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }

    let search_dirs = library_search_dirs();
    let has_xkb = has_library(&search_dirs, &["libxkbcommon.so.0", "libxkbcommon.so"]);
    let has_wayland = has_library(
        &search_dirs,
        &["libwayland-client.so.0", "libwayland-client.so"],
    );
    let has_gpu = has_library(
        &search_dirs,
        &["libvulkan.so.1", "libEGL.so.1", "libGL.so.1"],
    );

    let mut missing = Vec::new();
    if !has_xkb {
        missing.push("libxkbcommon (Wayland keyboard input)");
    }
    if !has_wayland {
        missing.push("libwayland-client (Wayland display)");
    }
    if !has_gpu {
        missing.push("libvulkan / libEGL (Vulkan or OpenGL/Zink graphics)");
    }

    if missing.is_empty() {
        return;
    }

    let distro = detect_distro();
    let in_toolbox =
        Path::new("/run/.toolboxenv").exists() || Path::new("/run/.containerenv").exists();

    println!(
        "cargo::warning=Missing Linux runtime libraries in this environment: {}",
        missing.join(", ")
    );
    if let Some(cmd) = install_command(distro, !has_xkb, !has_wayland, !has_gpu) {
        println!("cargo::warning=To run `th07` in this environment, install them with: {cmd}");
    }
    if in_toolbox {
        println!(
            "cargo::warning=Note: you appear to be inside a container/toolbox. After `cargo run --release -- install ...`, launch `~/.local/bin/th07` (or the app menu entry) on your host desktop, which already has Wayland/PipeWire/XKB."
        );
    }
}

fn library_search_dirs() -> Vec<String> {
    let mut dirs = Vec::new();
    if let Ok(ld) = std::env::var("LD_LIBRARY_PATH") {
        for part in ld.split(':') {
            if !part.is_empty() {
                dirs.push(part.to_owned());
            }
        }
    }
    for standard in [
        "/usr/lib64",
        "/usr/lib",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/lib64",
        "/lib",
        "/lib/x86_64-linux-gnu",
        "/lib/aarch64-linux-gnu",
    ] {
        dirs.push(standard.to_owned());
    }
    dirs
}

fn has_library(dirs: &[String], names: &[&str]) -> bool {
    dirs.iter()
        .any(|dir| names.iter().any(|name| Path::new(dir).join(name).exists()))
}

#[derive(Clone, Copy)]
enum Distro {
    Fedora,
    Debian,
    Arch,
    Void,
    OpenSuse,
    Alpine,
    Gentoo,
    Unknown,
}

fn detect_distro() -> Distro {
    let Ok(content) = std::fs::read_to_string("/etc/os-release") else {
        return Distro::Unknown;
    };
    let lower = content.to_ascii_lowercase();
    let has = |needle: &str| lower.contains(needle);
    if has("id=fedora") || has("id_like=fedora") || has("silverblue") {
        Distro::Fedora
    } else if has("id=void") || has("void linux") {
        Distro::Void
    } else if has("id=debian") || has("id=ubuntu") || has("id_like=debian") || has("id_like=ubuntu")
    {
        Distro::Debian
    } else if has("id=arch") || has("id_like=arch") || has("cachyos") || has("manjaro") {
        Distro::Arch
    } else if has("opensuse") || has("id_like=\"suse") || has("suse") {
        Distro::OpenSuse
    } else if has("id=alpine") {
        Distro::Alpine
    } else if has("id=gentoo") {
        Distro::Gentoo
    } else {
        Distro::Unknown
    }
}

fn install_command(
    distro: Distro,
    need_xkb: bool,
    need_wayland: bool,
    need_gpu: bool,
) -> Option<String> {
    let (prefix, xkb, wayland, gpu) = match distro {
        Distro::Fedora => (
            "sudo dnf install",
            "libxkbcommon",
            "libwayland-client",
            "vulkan-loader mesa-vulkan-drivers",
        ),
        Distro::Debian => (
            "sudo apt install",
            "libxkbcommon0",
            "libwayland-client0",
            "libvulkan1 mesa-vulkan-drivers",
        ),
        Distro::Arch => (
            "sudo pacman -S",
            "libxkbcommon",
            "wayland",
            "vulkan-icd-loader",
        ),
        Distro::Void => (
            "sudo xbps-install",
            "libxkbcommon",
            "wayland",
            "vulkan-loader",
        ),
        Distro::OpenSuse => (
            "sudo zypper install",
            "libxkbcommon0",
            "libwayland-client0",
            "libvulkan1",
        ),
        Distro::Alpine => (
            "sudo apk add",
            "libxkbcommon",
            "wayland-libs-client",
            "vulkan-loader",
        ),
        Distro::Gentoo => (
            "sudo emerge",
            "x11-libs/libxkbcommon",
            "dev-libs/wayland",
            "media-libs/vulkan-loader",
        ),
        Distro::Unknown => return None,
    };

    let mut pkgs = Vec::new();
    if need_xkb {
        pkgs.push(xkb);
    }
    if need_wayland {
        pkgs.push(wayland);
    }
    if need_gpu {
        pkgs.push(gpu);
    }
    if pkgs.is_empty() {
        None
    } else {
        Some(format!("{prefix} {}", pkgs.join(" ")))
    }
}
