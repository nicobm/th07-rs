//! Embeds the git build identity used by `th07 --version` and checks the
//! build host for the Vulkan runtime required by the default feature set.
//!
//! All probes are pure Rust: `gix` reads the git metadata (no `git`
//! subprocess) and `std::fs` scans the system library/ICD directories (no
//! `ldconfig` subprocess).

use std::path::{Path, PathBuf};

fn has_vulkan_loader() -> bool {
    let mut dirs: Vec<PathBuf> = vec![
        "/usr/lib".into(),
        "/usr/lib64".into(),
        "/lib".into(),
        "/lib64".into(),
        "/usr/local/lib".into(),
        "/usr/local/lib64".into(),
    ];
    if let Ok(arch) = std::env::var("CARGO_CFG_TARGET_ARCH") {
        dirs.push(format!("/usr/lib/{arch}-linux-gnu").into());
        dirs.push(format!("/usr/lib64/{arch}-linux-gnu").into());
        dirs.push(format!("/lib/{arch}-linux-gnu").into());
    }
    if let Ok(ld_path) = std::env::var("LD_LIBRARY_PATH") {
        dirs.extend(std::env::split_paths(&ld_path));
    }
    dirs.iter().any(|dir| {
        dir.join("libvulkan.so.1").exists() || dir.join("libvulkan.so").exists()
    })
}

fn has_vulkan_icd() -> bool {
    for key in ["VK_ICD_FILENAMES", "VK_DRIVER_FILES"] {
        if let Ok(value) = std::env::var(key)
            && value
                .split(':')
                .filter(|entry| !entry.is_empty())
                .any(|entry| Path::new(entry).is_file())
        {
            return true;
        }
    }
    let mut dirs: Vec<PathBuf> = vec![
        "/usr/share/vulkan/icd.d".into(),
        "/usr/local/share/vulkan/icd.d".into(),
        "/etc/vulkan/icd.d".into(),
    ];
    if let Ok(xdg_data) = std::env::var("XDG_DATA_DIRS") {
        dirs.extend(
            xdg_data
                .split(':')
                .filter(|entry| !entry.is_empty())
                .map(|entry| Path::new(entry).join("vulkan/icd.d")),
        );
    }
    dirs.iter().any(|dir| {
        std::fs::read_dir(dir).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                entry.path().extension().is_some_and(|ext| ext == "json")
            })
        })
    })
}

fn check_vulkan_feature() {
    let vulkan_feature = std::env::var_os("CARGO_FEATURE_VULKAN").is_some();
    let gl_feature = std::env::var_os("CARGO_FEATURE_GL").is_some();
    if !vulkan_feature || gl_feature {
        return;
    }
    let has_loader = has_vulkan_loader();
    let has_icd = has_vulkan_icd();
    if !has_loader || !has_icd {
        let missing = match (has_loader, has_icd) {
            (false, false) => "libvulkan and Vulkan ICD JSON",
            (false, true) => "libvulkan.so.1",
            (true, false) => "Vulkan ICD JSON",
            (true, true) => "Vulkan runtime",
        };
        println!(
            "cargo:warning=Vulkan runtime not detected on this build host ({missing} missing); \
             the default build compiles to Vulkan only. Cargo resolves features before \
             build.rs runs, so switch explicitly with \
             `cargo build --release --no-default-features --features gl` for the pure \
             OpenGL/EGL fallback."
        );
    }
}

fn git_identity() -> String {
    let Ok(repo) = gix::discover(".") else {
        return "unknown".to_owned();
    };
    let git_dir = repo.git_dir();
    for name in ["HEAD", "index", "packed-refs", "refs"] {
        println!("cargo:rerun-if-changed={}", git_dir.join(name).display());
    }
    let Ok(id) = repo.head_id() else {
        return "unknown".to_owned();
    };
    let mut short = id.to_hex_with_len(7).to_string();
    if repo.is_dirty().unwrap_or(false) {
        short.push_str("-dirty");
    }
    short
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-env-changed=LD_LIBRARY_PATH");
    println!("cargo:rerun-if-env-changed=VK_ICD_FILENAMES");
    println!("cargo:rerun-if-env-changed=VK_DRIVER_FILES");
    println!("cargo:rerun-if-env-changed=XDG_DATA_DIRS");
    check_vulkan_feature();
    let commit = git_identity();
    println!("cargo:rustc-env=TH07_GIT_COMMIT={commit}");
}
